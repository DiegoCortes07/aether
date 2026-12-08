//! Antigravity plan quota, read from the user's own `agy` through its `usage` subcommand.
//!
//! `agy usage` prints one tab-separated row per limit:
//! `group<TAB>limit name<TAB>NN%<TAB>reset time (ISO 8601)`, where NN% is what REMAINS.
//! No model is called and no credential is read: `agy` uses its own session. The rows are shown
//! as meters like the other agents (used = 100 - remaining). Unknown rows are skipped, never guessed.
//!
//! That poll is off (`ENABLED`). The quota panel reads the passive status line instead (`agy_statusline`); what is
//! left here to run is `OnDemand`: `agy usage --json` once, when the user asks, behind a five-minute cache.
use crate::agy_statusline::{self, Origin, Reading};
use crate::model::Agent;
use crate::opencode_process::{self, Failure};
use crate::timeutil::parse_iso_ms;
use crate::usage::{PlanUsage, UsageSink, UsageWindow};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static STOPPED: AtomicBool = AtomicBool::new(false);
const TIMEOUT: Duration = Duration::from_secs(40);
const LIMIT: usize = 64 * 1024;
const EVERY: Duration = Duration::from_secs(300);
const RETRY: Duration = Duration::from_secs(90);

pub fn stop() { STOPPED.store(true, Ordering::SeqCst); }

/// Parses the `/usage` output. None when no row could be understood.
pub fn parse(output: &str, now_ms: u64) -> Option<PlanUsage> {
    let mut rows: Vec<(u8, UsageWindow)> = Vec::new();
    for raw in output.lines().take(64) {
        let line = strip_ansi(raw);
        let cols: Vec<&str> = line.trim_matches(['\r', '\n']).split('\t').map(str::trim).collect();
        let [group, name, remaining, reset] = cols[..] else { continue };
        let Some(remaining) = remaining.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok())
            .filter(|p| p.is_finite() && (0.0..=100.0).contains(p)) else { continue };
        if group.is_empty() { continue; }
        let lower = name.to_ascii_lowercase();
        let (window, mins) = if lower.contains("five hour") || lower.contains("5 hour") { ("5h", Some(300)) }
            else if lower.contains("weekly") || lower.contains("week") { ("weekly", Some(10_080)) }
            else { (name, None) };
        // The most valuable models first, then the other Gemini models, then the rest.
        let g = group.to_ascii_lowercase();
        let rank = if g.contains("argon") || g.contains("neon") { 0 } else if g.contains("gemini") { 1 } else { 2 };
        rows.push((rank, UsageWindow {
            label: format!("{group} · {window}"),
            used_percent: 100.0 - remaining,
            window_mins: mins,
            resets_at: parse_iso_ms(reset),
        }));
    }
    if rows.is_empty() { return None; }
    rows.sort_by_key(|(rank, _)| *rank); // stable: source order is kept inside a group
    Some(PlanUsage {
        agent: Agent::Agy,
        plan: None,
        windows: rows.into_iter().map(|(_, w)| w).collect(),
        updated_ms: now_ms,
        source: "Antigravity /usage".to_owned(),
    })
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() { break; }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `agy usage` prints the quota rows and exits. Feeding `/usage` to the interactive `agy` started the whole app,
/// which opened a console window of its own on the user's desktop even under the hidden runner.
fn command() -> Command {
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        // Through cmd so an npm-style `agy.cmd` shim resolves too; raw_arg keeps cmd's /s /c quoting.
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/s", "/c"]).raw_arg("\"agy usage\"");
        c
    };
    #[cfg(not(windows))]
    let cmd = {
        let mut c = Command::new("agy");
        c.arg("usage");
        c
    };
    cmd
}

fn collect() -> Result<PlanUsage, Failure> {
    let bytes = opencode_process::run(command(), &STOPPED, TIMEOUT, LIMIT)?;
    let text = String::from_utf8_lossy(&bytes);
    parse(&text, crate::collector::now_ms()).ok_or(Failure::Io)
}

/// AGY quota polling is off: `agy usage` sometimes starts a child with a console of its own, and the
/// default terminal (Windows Terminal) shows it on the user's desktop, even when `agy` runs on a hidden
/// desktop or window station. Flip this to bring the polling back; everything else stays wired.
pub const ENABLED: bool = false;

/// Polls every few minutes; quietly retries when `agy` is missing or logged out.
pub fn spawn(sink: UsageSink) -> std::thread::JoinHandle<()> {
    STOPPED.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        while !STOPPED.load(Ordering::SeqCst) {
            let wait = match collect() {
                Ok(usage) => {
                    sink(usage);
                    EVERY
                }
                Err(Failure::Stopped) => return,
                Err(_) => RETRY,
            };
            for _ in 0..wait.as_secs() {
                if STOPPED.load(Ordering::SeqCst) { return; }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Gemini Models\tWeekly Limit Remaining\t99%\t2026-11-07T14:57:30Z\n\
Gemini Models\tFive Hour Limit Remaining\t99%\t2026-11-02T17:10:28Z\n\
Claude and GPT models\tWeekly Limit Remaining\t78%\t2026-11-09T02:14:15Z\n\
Claude and GPT models\tFive Hour Limit Remaining\t95%\t2026-11-02T17:13:11Z\n\
Gemini 4 Argon\tGemini 4 Argon Weekly Limit\t83%\t2026-11-06T14:01:29Z\n";

    #[test]
    fn rows_become_meters_with_used_equal_to_one_hundred_minus_remaining() {
        let u = parse(SAMPLE, 7).unwrap();
        assert_eq!(u.agent, Agent::Agy);
        assert_eq!(u.updated_ms, 7);
        assert_eq!(u.windows.len(), 5);
        let argon = &u.windows[0];
        assert_eq!(argon.label, "Gemini 4 Argon · weekly");
        assert_eq!(argon.used_percent, 17.0);
        assert_eq!(argon.window_mins, Some(10_080));
        assert!(argon.resets_at.is_some());
        let five = u.windows.iter().find(|w| w.label == "Claude and GPT models · 5h").unwrap();
        assert_eq!(five.used_percent, 5.0);
        assert_eq!(five.window_mins, Some(300));
    }

    #[test]
    fn argon_and_neon_come_first_then_gemini_then_the_rest_keeping_source_order_inside_a_group() {
        let sample = format!("{SAMPLE}Gemini 4 Neon\tGemini 4 Neon Weekly Limit\t91%\t2026-11-06T14:01:29Z\n");
        let labels: Vec<_> = parse(&sample, 1).unwrap().windows.into_iter().map(|w| w.label).collect();
        assert_eq!(labels, vec![
            "Gemini 4 Argon · weekly", "Gemini 4 Neon · weekly",
            "Gemini Models · weekly", "Gemini Models · 5h",
            "Claude and GPT models · weekly", "Claude and GPT models · 5h",
        ]);
    }

    #[test]
    fn terminal_noise_and_unreadable_rows_are_ignored_not_guessed() {
        let noisy = "\u{1b}[2J\u{1b}[0mbanner\r\nGemini Models\tWeekly Limit Remaining\t99%\t2026-11-07T14:57:30Z\r\n\
bad row\n\tFive Hour\t50%\t2026-11-02T17:10:28Z\nX\tWeekly\tNaN%\t2026-11-02T17:10:28Z\nX\tWeekly\t140%\t2026-11-02T17:10:28Z\n";
        let u = parse(noisy, 1).unwrap();
        assert_eq!(u.windows.len(), 1);
        assert_eq!(u.windows[0].label, "Gemini Models · weekly");
        assert!(parse("nothing useful here\n", 1).is_none());
        assert!(parse("", 1).is_none());
    }

    /// Runs the real `agy` (needs it installed and logged in): cargo test --lib live_agy -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_agy_usage_is_readable_through_the_bounded_runner() {
        let u = collect().expect("`agy usage` through cmd.exe and the job runner");
        assert!(!u.windows.is_empty());
        for w in &u.windows {
            println!("{} -> {:.0}% used, resets {:?}", w.label, w.used_percent, w.resets_at);
            assert!((0.0..=100.0).contains(&w.used_percent));
        }
    }

    /// The interactive `agy` (fed `/usage` on stdin) starts its full app, which opens a console window of its own
    /// even under a hidden parent; the `usage` subcommand prints the same rows and opens nothing.
    #[test]
    fn the_quota_is_asked_with_the_usage_subcommand_never_the_interactive_app() {
        let cmd = command();
        let program = cmd.get_program().to_string_lossy().into_owned();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        if cfg!(windows) {
            assert_eq!(program, "cmd.exe");
            assert_eq!(args, ["/d", "/s", "/c", "\"agy usage\""]);
        } else {
            assert_eq!(program, "agy");
            assert_eq!(args, ["usage"]);
        }
        assert!(args.iter().all(|a| !a.contains("/usage") && !a.contains('|')), "no stdin pipe into the interactive app: {args:?}");
    }

    #[test]
    fn an_unknown_limit_name_is_kept_as_is_without_a_window_length() {
        let u = parse("Other\tMonthly Credits Remaining\t40%\t2026-12-01T00:00:00Z\n", 1).unwrap();
        assert_eq!(u.windows[0].label, "Other · Monthly Credits Remaining");
        assert_eq!(u.windows[0].window_mins, None);
        assert_eq!(u.windows[0].used_percent, 60.0);
    }
}

// ---------- on demand: `agy usage --json`, only when the user asks ----------

/// The user's own word that an on-demand `agy usage` may run although no window-safety probe has passed: set to `1`.
pub const ON_DEMAND_ENV: &str = "AETHER_AGY_USAGE_ON_DEMAND";

/// No probe has shown `agy usage` free of windows: in five launches from a GUI parent one coincided with a new Windows
/// Terminal window (docs/agy-gui-probe-windows.md). Until one passes, an on-demand read needs `ON_DEMAND_ENV`.
pub const WINDOW_SAFETY_PROVEN: bool = false;

/// A reading younger than this answers a request without starting `agy`.
pub const CACHE_MS: u64 = 5 * 60_000;

/// Whether an on-demand `agy usage` may run at all: a passed window-safety probe, or the user's explicit word.
pub fn on_demand_allowed(var: &dyn Fn(&str) -> Option<String>) -> bool {
    WINDOW_SAFETY_PROVEN || var(ON_DEMAND_ENV).as_deref().map(str::trim) == Some("1")
}

/// What starts `agy usage --json` and returns its stdout. Injected, so no test starts `agy`.
pub trait Runner: Send + Sync {
    fn run(&self) -> Result<Vec<u8>, Failure>;
}

/// The user's own `agy`, started directly (the launch shape the probe measured) under the bounded runner: no window
/// of its own, a job object, a timeout and an output cap. `--json` exists from CLI 1.5.22.
pub struct AgyCli;

impl Runner for AgyCli {
    fn run(&self) -> Result<Vec<u8>, Failure> {
        let mut command = Command::new("agy");
        command.args(["usage", "--json"]);
        opencode_process::run(command, &AtomicBool::new(false), TIMEOUT, LIMIT)
    }
}

/// The reading in the output of `agy usage --json`: `status` is `SUCCESS` and the buckets sit under
/// `command.data.groups[].buckets[]`, each with its `id` and the fields the status line gives (`remaining_fraction`,
/// `reset_time`). `None` for anything else; nothing is guessed.
pub fn parse_json(output: &str, now_ms: u64) -> Option<Reading> {
    let v: serde_json::Value = serde_json::from_str(output.trim()).ok()?;
    if v.get("status")?.as_str()? != "SUCCESS" { return None; }
    let mut found = serde_json::Map::new();
    for group in v.get("command")?.get("data")?.get("groups")?.as_array()?.iter().take(16) {
        for bucket in group.get("buckets").and_then(serde_json::Value::as_array).into_iter().flatten().take(16) {
            if let Some(id) = bucket.get("id").and_then(serde_json::Value::as_str) { found.insert(id.to_owned(), bucket.clone()); }
        }
    }
    Reading::from_buckets(&found, Origin::UsageCommand, now_ms)
}

/// How a request ended.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// A reading younger than `CACHE_MS` was already there: `agy` was not started.
    Cached(Reading),
    /// `agy usage --json` ran and its reading was stored.
    Fresh(Reading),
    /// On-demand reads are off (`on_demand_allowed`): `agy` was not started.
    Refused,
    Failed(Failure),
}

/// The on-demand read. It runs only inside `request`, which only the user's explicit command calls; it has no timer.
/// The cache is the reading file itself, so a fresh status line reading answers too.
pub struct OnDemand<R> {
    runner: R,
    /// The data folder that holds the reading.
    dir: std::path::PathBuf,
    allowed: bool,
    flight: std::sync::Mutex<()>,
}

impl<R: Runner> OnDemand<R> {
    pub fn new(runner: R, dir: std::path::PathBuf, allowed: bool) -> Self {
        Self { runner, dir, allowed, flight: std::sync::Mutex::new(()) }
    }

    #[cfg(test)]
    pub(crate) fn runner(&self) -> &R { &self.runner }

    /// One at a time: a request made while another is in flight waits for it and is answered by its reading.
    pub fn request(&self, now_ms: u64) -> Answer {
        let _flight = self.flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let agy_statusline::Loaded::Reading(last) = agy_statusline::load(&self.dir.join(agy_statusline::READING_FILE)) {
            if now_ms.saturating_sub(last.written_ms) < CACHE_MS { return Answer::Cached(last); }
        }
        if !self.allowed { return Answer::Refused; }
        let bytes = match self.runner.run() {
            Ok(bytes) => bytes,
            Err(failure) => return Answer::Failed(failure),
        };
        let Some(reading) = parse_json(&String::from_utf8_lossy(&bytes), now_ms) else { return Answer::Failed(Failure::Io) };
        match agy_statusline::write_reading(&self.dir, &reading) {
            Ok(()) => Answer::Fresh(reading),
            Err(_) => Answer::Failed(Failure::Io),
        }
    }
}

#[cfg(test)]
mod on_demand_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    const T0: u64 = 1_795_000_000_000;
    /// The shape of `agy usage --json` (CLI 1.5.25) as users pasted it in google-antigravity/antigravity-cli#2278 and
    /// #2140, with made-up numbers.
    const RECORDED: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
        {"name":"Gemini Models","buckets":[
            {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.75,"reset_time":"2026-12-12T07:50:32Z"},
            {"id":"gemini-5h","window":"5h","remaining_fraction":0.5,"reset_time":"2026-12-07T19:25:26Z"}]},
        {"name":"Claude and GPT models","buckets":[
            {"id":"3p-5h","window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"}]}]}}}"#;

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("aether-agy-on-demand-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    /// Counts its runs; answers `output` after `delay`.
    #[derive(Clone)]
    struct Fake { runs: Arc<AtomicUsize>, output: Result<&'static str, ()>, delay: Duration }
    impl Fake {
        fn answering(output: &'static str) -> Self { Self { runs: Arc::default(), output: Ok(output), delay: Duration::ZERO } }
        fn runs(&self) -> usize { self.runs.load(Ordering::SeqCst) }
    }
    impl Runner for Fake {
        fn run(&self) -> Result<Vec<u8>, Failure> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.output.map(|text| text.as_bytes().to_vec()).map_err(|()| Failure::Timeout)
        }
    }

    #[test]
    fn the_json_output_becomes_the_same_windows_as_the_status_line() {
        let usage = parse_json(RECORDED, T0).unwrap().plan_usage();
        assert_eq!((usage.agent, usage.updated_ms, usage.source.as_str()), (Agent::Agy, T0, "Antigravity usage"));
        let rows: Vec<_> = usage.windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.window_mins)).collect();
        assert_eq!(rows, vec![("5 hours", 50.0, Some(300)), ("Weekly", 25.0, Some(10_080))], "the epoch bucket is left out");
        for nothing in ["", "not json", r#"{"status":"ERROR"}"#, r#"{"status":"SUCCESS"}"#, r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#] {
            assert!(parse_json(nothing, T0).is_none(), "{nothing}");
        }
    }

    #[test]
    fn on_demand_reads_are_off_until_a_probe_passes_or_the_user_says_so() {
        assert!(!WINDOW_SAFETY_PROVEN, "no window-safety probe has passed");
        assert!(!on_demand_allowed(&|_| None));
        assert!(!on_demand_allowed(&|_| Some("true".into())) && !on_demand_allowed(&|_| Some(String::new())));
        assert!(on_demand_allowed(&|name| (name == ON_DEMAND_ENV).then(|| "1".to_owned())));
    }

    #[test]
    fn no_request_no_run_and_a_refused_request_does_not_run_either() {
        let (dir, fake) = (Dir::new(), Fake::answering(RECORDED));
        let closed = OnDemand::new(fake.clone(), dir.0.clone(), false);
        assert_eq!(fake.runs(), 0, "building it starts nothing");
        assert_eq!(closed.request(T0), Answer::Refused);
        assert_eq!(fake.runs(), 0);
        assert_eq!(agy_statusline::load(&dir.0.join(agy_statusline::READING_FILE)), agy_statusline::Loaded::Missing);
    }

    #[test]
    fn a_request_runs_once_stores_the_reading_and_is_answered_from_it_for_five_minutes() {
        let (dir, fake) = (Dir::new(), Fake::answering(RECORDED));
        let on_demand = OnDemand::new(fake.clone(), dir.0.clone(), true);
        let Answer::Fresh(first) = on_demand.request(T0) else { panic!("the first request runs") };
        assert_eq!((first.written_ms, first.origin), (T0, Origin::UsageCommand));
        assert_eq!(agy_statusline::load(&dir.0.join(agy_statusline::READING_FILE)), agy_statusline::Loaded::Reading(first.clone()));
        assert_eq!(on_demand.request(T0 + CACHE_MS - 1), Answer::Cached(first));
        assert_eq!(fake.runs(), 1);
        assert!(matches!(on_demand.request(T0 + CACHE_MS), Answer::Fresh(_)));
        assert_eq!(fake.runs(), 2, "after five minutes it is asked again");
    }

    #[test]
    fn a_fresh_status_line_reading_answers_without_starting_agy_even_when_reads_are_off() {
        let (dir, fake) = (Dir::new(), Fake::answering(RECORDED));
        let line = Reading::from_status_line(&serde_json::json!({ "quota": { "gemini-5h": { "remaining_fraction": 0.5, "reset_time": "2026-12-07T19:25:26Z" } } }), T0).unwrap();
        agy_statusline::write_reading(&dir.0, &line).unwrap();
        for allowed in [false, true] {
            assert_eq!(OnDemand::new(fake.clone(), dir.0.clone(), allowed).request(T0 + 60_000), Answer::Cached(line.clone()));
        }
        assert_eq!(fake.runs(), 0);
    }

    #[test]
    fn requests_made_together_start_agy_once() {
        let dir = Dir::new();
        let fake = Fake { delay: Duration::from_millis(150), ..Fake::answering(RECORDED) };
        let on_demand = Arc::new(OnDemand::new(fake.clone(), dir.0.clone(), true));
        let answers: Vec<Answer> = std::thread::scope(|s| {
            let asked: Vec<_> = (0..4).map(|_| { let one = on_demand.clone(); s.spawn(move || one.request(T0)) }).collect();
            asked.into_iter().map(|a| a.join().unwrap()).collect()
        });
        assert_eq!(fake.runs(), 1, "single flight");
        assert_eq!(answers.iter().filter(|a| matches!(a, Answer::Fresh(_))).count(), 1);
        assert_eq!(answers.iter().filter(|a| matches!(a, Answer::Cached(_))).count(), 3, "the others were answered by its reading");
    }

    #[test]
    fn a_failed_or_unreadable_run_stores_nothing() {
        let dir = Dir::new();
        let failing = Fake { output: Err(()), ..Fake::answering("") };
        assert_eq!(OnDemand::new(failing, dir.0.clone(), true).request(T0), Answer::Failed(Failure::Timeout));
        assert_eq!(OnDemand::new(Fake::answering("Gemini Models\tWeekly\t99%\t2026-11-07T14:57:30Z\n"), dir.0.clone(), true).request(T0), Answer::Failed(Failure::Io));
        assert_eq!(agy_statusline::load(&dir.0.join(agy_statusline::READING_FILE)), agy_statusline::Loaded::Missing);
    }

    /// The on-demand read has one caller, the user's explicit command; no host, watcher or panel reaches it.
    #[test]
    fn only_the_explicit_command_reaches_the_on_demand_read() {
        let callers = [
            ("observer/capture.rs", include_str!("observer/capture.rs")), ("observer/headless.rs", include_str!("observer/headless.rs")),
            ("observer/runtime.rs", include_str!("observer/runtime.rs")), ("agy_statusline.rs", include_str!("agy_statusline.rs")),
            ("agy_watcher.rs", include_str!("agy_watcher.rs")), ("tui/observer.rs", include_str!("tui/observer.rs")),
            ("tui/quota.rs", include_str!("tui/quota.rs")), ("tui/hud.rs", include_str!("tui/hud.rs")),
        ];
        for (file, source) in callers {
            assert!(!source.contains("OnDemand") && !source.contains("AgyCli"), "{file} must not start `agy usage`");
        }
        assert!(include_str!("setup/agy.rs").contains("OnDemand::new(AgyCli"), "the explicit command is its caller");
        assert!(!ENABLED, "and the background poll stays off");
    }
}
