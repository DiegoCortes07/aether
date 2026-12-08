//! Antigravity plan quota, read passively from the `agy` status line.
//!
//! `agy` runs the user's `statusLine.command` on every agent state change and pipes a JSON object to it. That object
//! carries `quota` (bucket id → `remaining_fraction`, `reset_time`, `reset_in_seconds`, optional `disabled`) and
//! `plan_tier`. Three parts live here:
//! - the hook (`hook_main`, the `aether-agy-statusline` binary): keeps only `quota` and `plan_tier`, writes them
//!   atomically to `READING_FILE` in Aether's data folder, then runs the status line command the user had before
//!   and lets it print. It never stores the rest of the payload (the account e-mail, the folder, the session);
//! - the reading (`Reading`): that file, turned into a `PlanUsage` the quota panel draws like any other provider;
//! - the reader (`spawn`): one parked thread that looks at the file's size and time every few seconds and reads it
//!   only when they change. It starts no process, makes no network call and reads no credential.
//!
//! The reading exists only while an interactive `agy` session is open, so its age travels with it (`updated_ms` is
//! when the hook wrote it) and the panel says how old it is.
use crate::model::Agent;
use crate::timeutil::parse_iso_ms;
use crate::usage::{AgyStatusSink, AgyUsageState, AgyUsageStatus, PlanUsage, UsageSink, UsageWindow};
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The hook binary's name without extension; a status line command that contains it is Aether's.
pub const HOOK_NAME: &str = "aether-agy-statusline";
/// The last reading, in the data folder.
pub(crate) const READING_FILE: &str = "agy-quota.json";
/// What the hook chains to and what `uninstall` puts back, in the data folder (written by `setup::agy`).
pub(crate) const HOOK_FILE: &str = "agy-statusline-hook.json";
/// The status line payload is a few kilobytes; more than this is not read.
const INPUT_LIMIT: u64 = 1024 * 1024;
const FILE_LIMIT: u64 = 64 * 1024;
const MAX_BUCKETS: usize = 32;
/// An unchanged quota is rewritten at most this often, so a busy session does not write the file three times a second.
const REWRITE_AFTER_MS: u64 = 60_000;
/// How often the reader looks at the file's size and time.
const POLL: Duration = Duration::from_secs(5);
const DAY_MS: u64 = 86_400_000;

/// Who produced a reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    StatusLine,
    /// `agy usage --json`, asked for by the user (the on-demand read in `agy_usage`).
    UsageCommand,
}

impl Origin {
    fn key(self) -> &'static str {
        match self {
            Self::StatusLine => "statusline",
            Self::UsageCommand => "usage",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::StatusLine => "Antigravity status line",
            Self::UsageCommand => "Antigravity usage",
        }
    }
}

/// What is kept of one report: the buckets, the plan and when it was written. Nothing else of the payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub written_ms: u64,
    pub origin: Origin,
    pub plan_tier: Option<String>,
    /// Bucket id → the fields of `bucket`.
    pub quota: Map<String, Value>,
}

/// The fields of one bucket that are kept, each only with its expected type. `reset_in_seconds` is kept only when
/// there is no `reset_time`: it changes every second, and an unchanged reading must compare equal.
fn bucket(raw: &Value) -> Option<Value> {
    let raw = raw.as_object()?;
    let mut kept = Map::new();
    for key in ["remaining_fraction", "remaining_amount"] {
        if let Some(n) = raw.get(key).filter(|v| v.is_number()) { kept.insert(key.into(), n.clone()); }
    }
    match raw.get("reset_time").and_then(Value::as_str).filter(|t| t.len() <= 40) {
        Some(time) => { kept.insert("reset_time".into(), json!(time)); }
        None => if let Some(n) = raw.get("reset_in_seconds").filter(|v| v.is_number()) { kept.insert("reset_in_seconds".into(), n.clone()); },
    }
    if let Some(disabled) = raw.get("disabled").and_then(Value::as_bool) { kept.insert("disabled".into(), json!(disabled)); }
    Some(Value::Object(kept))
}

fn buckets(raw: &Map<String, Value>) -> Map<String, Value> {
    let plain = |id: &str| !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    raw.iter().filter(|(id, _)| plain(id)).filter_map(|(id, b)| Some((id.clone(), bucket(b)?))).take(MAX_BUCKETS).collect()
}

fn plan_tier(raw: Option<&Value>) -> Option<String> {
    let text: String = raw?.as_str()?.chars().filter(|c| !c.is_control()).take(48).collect();
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

impl Reading {
    /// The reading of a status line payload; `None` when it carries no quota bucket (the last reading then stays).
    pub fn from_status_line(payload: &Value, now_ms: u64) -> Option<Self> {
        let quota = buckets(payload.get("quota")?.as_object()?);
        if quota.is_empty() { return None; }
        Some(Self { written_ms: now_ms, origin: Origin::StatusLine, plan_tier: plan_tier(payload.get("plan_tier")), quota })
    }

    /// A reading built from buckets already collected (`agy_usage`, from `agy usage --json`).
    pub(crate) fn from_buckets(raw: &Map<String, Value>, origin: Origin, now_ms: u64) -> Option<Self> {
        let quota = buckets(raw);
        (!quota.is_empty()).then_some(Self { written_ms: now_ms, origin, plan_tier: None, quota })
    }

    pub(crate) fn to_json(&self) -> String {
        json!({ "schema": 1, "written_ms": self.written_ms, "origin": self.origin.key(), "plan_tier": self.plan_tier, "quota": self.quota }).to_string()
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let origin = match v.get("origin")?.as_str()? {
            "statusline" => Origin::StatusLine,
            "usage" => Origin::UsageCommand,
            _ => return None,
        };
        Some(Self { written_ms: v.get("written_ms")?.as_u64()?, origin, plan_tier: plan_tier(v.get("plan_tier")), quota: buckets(v.get("quota")?.as_object()?) })
    }

    /// The reading as the quota panel takes it: one window per usable bucket, Gemini first and the short window
    /// first. A bucket is left out when it is `disabled`, when its `reset_time` is the epoch (a family the account
    /// does not have) or when it has no fraction between 0 and 1: nothing is guessed. No window at all is still an
    /// answer (`windows` is empty), so an earlier reading does not linger.
    pub fn plan_usage(&self) -> PlanUsage {
        struct Row { rank: u8, family: String, token: String, mins: Option<u64>, window: UsageWindow }
        let mut rows = Vec::new();
        for (id, b) in &self.quota {
            if b.get("disabled").and_then(Value::as_bool) == Some(true) { continue; }
            let Some(left) = b.get("remaining_fraction").and_then(Value::as_f64).filter(|f| f.is_finite() && (0.0..=1.0).contains(f)) else { continue };
            let relative = || b.get("reset_in_seconds").and_then(Value::as_f64).filter(|s| s.is_finite() && *s > 0.0).map(|s| self.written_ms + (s * 1000.0) as u64);
            let resets_at = match b.get("reset_time").and_then(Value::as_str).map(parse_iso_ms) {
                Some(Some(at)) if at < DAY_MS => continue,
                Some(Some(at)) => Some(at),
                Some(None) | None => relative(),
            };
            let (family, token) = id.rsplit_once('-').unwrap_or((id.as_str(), ""));
            let mins = window_mins(token);
            let (family, token) = if mins.is_some() { (family, token) } else { (id.as_str(), "") };
            rows.push(Row {
                rank: u8::from(!family.eq_ignore_ascii_case("gemini")),
                family: family.to_owned(),
                token: token.to_owned(),
                mins,
                window: UsageWindow { label: String::new(), used_percent: (1.0 - left) * 100.0, window_mins: mins, resets_at },
            });
        }
        rows.sort_by(|a, b| (a.rank, &a.family, a.mins.unwrap_or(u64::MAX)).cmp(&(b.rank, &b.family, b.mins.unwrap_or(u64::MAX))));
        let families = rows.iter().map(|r| r.family.as_str()).collect::<std::collections::BTreeSet<_>>().len();
        let windows = rows
            .into_iter()
            .map(|mut row| {
                row.window.label = match (families > 1, row.mins) {
                    // Two families share the window lengths: each row says whose it is.
                    (true, Some(_)) => format!("{} · {}", family_label(&row.family), row.token),
                    (false, Some(_)) => crate::usage::window_label(row.mins),
                    (_, None) => row.family.clone(),
                };
                row.window
            })
            .collect();
        PlanUsage { agent: Agent::Agy, plan: self.plan_tier.as_deref().map(plan_label), windows, updated_ms: self.written_ms, source: self.origin.label().to_owned() }
    }
}

/// The length of the window a bucket id ends with: `5h`, `weekly`, `daily`, `<n>d`, `<n>m`.
fn window_mins(token: &str) -> Option<u64> {
    let number = |suffix: char, each: u64| token.strip_suffix(suffix).and_then(|n| n.parse::<u64>().ok()).filter(|n| (1..=10_000).contains(n)).map(|n| n * each);
    match token {
        "weekly" => Some(10_080),
        "daily" => Some(1_440),
        _ => number('h', 60).or_else(|| number('d', 1_440)).or_else(|| number('m', 1)),
    }
}

/// The family of a bucket in the few cells a panel label has: `gemini` is «Gem», `3p` (the third-party models,
/// Claude and GPT) is «3P».
fn family_label(family: &str) -> String {
    match family.to_ascii_lowercase().as_str() {
        "gemini" => "Gem".to_owned(),
        "3p" => "3P".to_owned(),
        _ => family.to_owned(),
    }
}

/// «Google AI Pro» is «Pro» in the plan pill.
fn plan_label(tier: &str) -> String {
    tier.strip_prefix("Google AI ").filter(|rest| !rest.trim().is_empty()).unwrap_or(tier).trim().to_owned()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_LIMIT { return Err(std::io::ErrorKind::InvalidData.into()); }
    Ok(bytes)
}

/// Writes through a temporary file in the same folder and renames it over the reading, so a reader sees the old
/// file or the new one, never half of either.
pub(crate) fn write_reading(dir: &Path, reading: &Reading) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{READING_FILE}.{}.tmp", std::process::id()));
    let result = std::fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(reading.to_json().as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, dir.join(READING_FILE)));
    if result.is_err() { let _ = std::fs::remove_file(&tmp); }
    result
}

#[derive(Debug, PartialEq)]
pub(crate) enum Loaded {
    Missing,
    Unreadable,
    Reading(Reading),
}

pub(crate) fn load(path: &Path) -> Loaded {
    match read_bounded(path) {
        Ok(bytes) => std::str::from_utf8(&bytes).ok().and_then(Reading::parse).map_or(Loaded::Unreadable, Loaded::Reading),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Missing,
        Err(_) => Loaded::Unreadable,
    }
}

/// The status line command the user had before the hook was installed, when there was one. Never the hook itself:
/// a record that named it would make every run start another.
fn chained_command(dir: &Path) -> Option<String> {
    let v: Value = serde_json::from_slice(&read_bounded(&dir.join(HOOK_FILE)).ok()?).ok()?;
    v.get("chain")?.as_str().map(str::to_owned).filter(|c| !c.trim().is_empty() && !c.contains(HOOK_NAME))
}

/// One run of the hook: keep the quota of `input` in `dir`, then hand `input` to the user's own status line command
/// (`chain`), whose output is the status line. A payload without quota, or one that cannot be read, changes nothing.
pub(crate) fn hook(dir: &Path, input: &[u8], now_ms: u64, chain: &mut dyn FnMut(&str, &[u8])) {
    let reading = serde_json::from_slice::<Value>(input).ok().and_then(|payload| Reading::from_status_line(&payload, now_ms));
    if let Some(reading) = reading {
        let unchanged = matches!(load(&dir.join(READING_FILE)), Loaded::Reading(last)
            if last.origin == reading.origin && last.quota == reading.quota && last.plan_tier == reading.plan_tier
                && now_ms.saturating_sub(last.written_ms) < REWRITE_AFTER_MS);
        if !unchanged { let _ = write_reading(dir, &reading); }
    }
    if let Some(command) = chained_command(dir) { chain(&command, input); }
}

/// The shell `agy` itself runs a status line command with: `cmd /c` on Windows, `sh -c` elsewhere.
fn shell(command: &str) -> std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `agy` expands a leading `~`; `cmd` does not.
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let expanded = match command.strip_prefix("~/").or_else(|| command.strip_prefix("~\\")) {
            Some(rest) if !home.is_empty() => format!("{home}\\{rest}"),
            _ => command.to_owned(),
        };
        let mut cmd = std::process::Command::new("cmd.exe");
        // `/s /c "<line>"` runs the line as written, quotes included.
        cmd.args(["/d", "/s", "/c"]).raw_arg(format!("\"{expanded}\""));
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = std::process::Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

/// Runs the user's own command in the console the hook already has (no window of its own), with the payload on its
/// stdin; what it prints goes straight to `agy`. A command that cannot start prints nothing.
fn run_chained(command: &str, input: &[u8]) {
    let mut cmd = shell(command);
    cmd.stdin(std::process::Stdio::piped());
    let Ok(mut child) = cmd.spawn() else { return };
    if let Some(mut stdin) = child.stdin.take() { let _ = stdin.write_all(input); }
    let _ = child.wait();
}

/// Entry of the `aether-agy-statusline` binary. Always 0 and silent on its own: `agy` turns a status line off after
/// repeated failures, and a quota reading is never worth the user's status line.
pub fn hook_main() -> i32 {
    let mut input = Vec::new();
    let _ = std::io::stdin().lock().take(INPUT_LIMIT).read_to_end(&mut input);
    if let Some(dir) = crate::platform_paths::data_root() { hook(&dir, &input, now_ms(), &mut run_chained); }
    0
}

/// Whether `settings` (the parsed `settings.json` of `agy`) runs the hook: its status line command is Aether's and
/// the status line is not turned off.
pub(crate) fn installed(settings: &Value) -> bool {
    let Some(line) = settings.get("statusLine") else { return false };
    line.get("enabled").and_then(Value::as_bool) != Some(false) && line.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(HOOK_NAME))
}

/// What the reader looks at: the reading and, to say why there is none, `agy`'s `settings.json`.
pub(crate) struct Sources {
    pub reading: PathBuf,
    pub settings: Option<PathBuf>,
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.modified().unwrap_or(UNIX_EPOCH), m.len()))
}

/// What one look found that is new: a reading to store, and a status when it changed.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Change {
    pub usage: Option<PlanUsage>,
    pub status: Option<AgyUsageStatus>,
}

/// Reads a file only when its size or time changed since the last look.
pub(crate) struct Watch {
    sources: Sources,
    reading: Option<Stamp>,
    settings: Option<Stamp>,
    hook_installed: bool,
    /// Whether a reading was handed on and is still what the store shows.
    delivered: bool,
    state: Option<AgyUsageState>,
}

impl Watch {
    pub(crate) fn new(sources: Sources) -> Self {
        Self { sources, reading: None, settings: None, hook_installed: false, delivered: false, state: None }
    }

    pub(crate) fn poll(&mut self) -> Change {
        let mut change = Change::default();
        let mut state = self.state;
        let seen = stamp(&self.sources.reading);
        if self.reading != Some(seen) {
            self.reading = Some(seen);
            state = match load(&self.sources.reading) {
                Loaded::Missing => {
                    // The reading is gone (the hook was uninstalled): what the store holds of it goes too.
                    if std::mem::take(&mut self.delivered) {
                        change.usage = Some(PlanUsage { agent: Agent::Agy, plan: None, windows: Vec::new(), updated_ms: now_ms(), source: Origin::StatusLine.label().to_owned() });
                    }
                    None
                }
                Loaded::Unreadable => Some(AgyUsageState::Unreadable),
                Loaded::Reading(reading) => {
                    let usage = reading.plan_usage();
                    let state = if usage.windows.is_empty() { AgyUsageState::NoQuota } else { AgyUsageState::Available };
                    change.usage = Some(usage);
                    self.delivered = true;
                    Some(state)
                }
            };
        }
        if seen.is_none() {
            // No reading: `settings.json` says whether the hook was ever installed.
            let settings = self.sources.settings.as_deref().and_then(stamp);
            if self.settings != Some(settings) {
                self.settings = Some(settings);
                self.hook_installed = self.sources.settings.as_deref().and_then(|path| read_bounded(path).ok())
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .is_some_and(|settings| installed(&settings));
            }
            state = Some(if self.hook_installed { AgyUsageState::Waiting } else { AgyUsageState::NotInstalled });
        }
        if state != self.state {
            self.state = state;
            change.status = state.map(|state| AgyUsageStatus { state });
        }
        change
    }
}

/// The reader thread: parked between looks, woken to stop.
pub(crate) struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub(crate) fn spawn(sources: Sources, usage: UsageSink, status: AgyStatusSink) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new().name("agy-statusline".into()).spawn(move || {
        let mut watch = Watch::new(sources);
        while !flag.load(Ordering::SeqCst) {
            let change = watch.poll();
            if let Some(found) = change.status { status(found); }
            if let Some(found) = change.usage { usage(found); }
            std::thread::park_timeout(POLL);
        }
    });
    Worker { stop, thread: thread.ok() }
}

impl Worker {
    /// Nonblocking.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = &self.thread { thread.thread().unpark(); }
    }

    pub(crate) fn join(mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

impl Drop for Worker {
    fn drop(&mut self) { self.stop(); }
}

#[cfg(test)]
mod tests;
