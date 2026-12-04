//! Antigravity plan quota, read from the user's own `agy` through its `usage` subcommand.
//!
//! `agy usage` prints one tab-separated row per limit:
//! `group<TAB>limit name<TAB>NN%<TAB>reset time (ISO 8601)`, where NN% is what REMAINS.
//! No model is called and no credential is read: `agy` uses its own session. The rows are shown
//! as meters like the other agents (used = 100 - remaining). Unknown rows are skipped, never guessed.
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
