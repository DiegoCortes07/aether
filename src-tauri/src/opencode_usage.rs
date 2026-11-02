//! Read-only, bounded snapshots from OpenCode 2.x; no prompts or credential access.
use serde::{Deserialize, Serialize};
use crate::opencode_process::{self, Failure};
use std::process::Command;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::Duration;

const LIMIT: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(25);
static STOPPED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cache { pub read: Option<u64>, pub write: Option<u64> }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tokens {
    pub input: Option<u64>, pub output: Option<u64>, pub reasoning: Option<u64>, pub cache: Option<Cache>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Range { pub from: u64, pub to: u64 }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    #[serde(rename = "providerID")]
    pub provider_id: String,
    pub variant: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelStats { pub model: Model, pub steps: Option<u64>, pub tokens: Option<Tokens>, pub cost: Option<f64> }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stats {
    pub range: Range,
    pub sessions: Option<u64>, pub subagents: Option<u64>, pub prompts: Option<u64>, pub steps: Option<u64>,
    pub tokens: Option<Tokens>, pub cost: Option<f64>,
    #[serde(default)]
    pub models: Vec<ModelStats>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report { pub state: &'static str, pub updated_ms: u64, pub snapshot: Option<Stats> }
impl Default for Report {
    fn default() -> Self { Self { state: "waiting", updated_ms: 0, snapshot: None } }
}

pub fn parse(raw: &str) -> Result<Stats, &'static str> {
    let s: Stats = serde_json::from_str(raw).map_err(|_| "error")?;
    let valid_cost = |c: Option<f64>| c.is_none_or(|n| n.is_finite() && n >= 0.0);
    if s.range.from > s.range.to || s.models.len() > 5 || !valid_cost(s.cost)
        || s.models.iter().any(|m| !valid_cost(m.cost)) { return Err("error"); }
    Ok(s)
}

pub fn stop() { STOPPED.store(true, Ordering::SeqCst); }

fn failure_state(failure: Failure) -> &'static str {
    match failure {
        Failure::Stopped | Failure::Unsupported => "unavailable",
        _ => "error",
    }
}

fn collect() -> Result<Stats, &'static str> {
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        // Preserve unavailable-vs-error without returning raw CLI diagnostics.
        if !std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("opencode.cmd").is_file())) {
            return Err("unavailable");
        }
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/s", "/c"]).raw_arg("\"opencode.cmd stats --json --cost --models --days 0 --limit 5\"");
        c
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("opencode");
    #[cfg(not(windows))]
    cmd.args(["stats", "--json", "--cost", "--models", "--days", "0", "--limit", "5"]);
    let bytes = opencode_process::run(cmd, &STOPPED, TIMEOUT, LIMIT).map_err(failure_state)?;
    parse(std::str::from_utf8(&bytes).map_err(|_| "error")?)
}

/// OpenCode statistics polling is off for now: free models expose no quota. Flip this (and
/// `SHOW_OPENCODE_USAGE` in ui/app.js) to bring the view back; everything else stays wired.
pub const ENABLED: bool = false;

pub fn spawn(sink: Arc<dyn Fn(Report) + Send + Sync>) -> std::thread::JoinHandle<()> {
    STOPPED.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        while !STOPPED.load(Ordering::SeqCst) {
            let result = collect();
            if STOPPED.load(Ordering::SeqCst) { break; }
            let (state, snapshot) = match result { Ok(s) => ("available", Some(s)), Err(e) => (e, None) };
            sink(Report { state, snapshot, updated_ms: crate::collector::now_ms() });
            for _ in 0..60 {
                if STOPPED.load(Ordering::SeqCst) { return; }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> serde_json::Value {
        json!({"range":{"from":10,"to":20},"sessions":1,"subagents":0,"prompts":1,"steps":1,
            "tokens":{"input":8658,"output":54,"reasoning":50,"cache":{"read":1920,"write":0}},"cost":0,
            "models":[{"model":{"id":"flash","providerID":"opencode","variant":"high"},"steps":1,
                "tokens":{"input":8658,"output":54,"reasoning":50,"cache":{"read":1920,"write":0}},"cost":0}]})
    }
    #[test]
    fn bounded_runner_failures_keep_report_categories() {
        for failure in [Failure::Timeout, Failure::Oversize, Failure::Exit, Failure::Io] {
            assert_eq!(failure_state(failure), "error");
        }
        for failure in [Failure::Stopped, Failure::Unsupported] {
            assert_eq!(failure_state(failure), "unavailable");
        }
    }
    #[test]
    fn parses_verified_shape_and_preserves_zero_vs_missing() {
        let mut v = sample();
        let s = parse(&v.to_string()).unwrap();
        assert_eq!(s.steps, Some(1));
        assert_eq!(s.cost, Some(0.0));
        assert_eq!(s.tokens.as_ref().unwrap().cache.as_ref().unwrap().write, Some(0));
        assert_eq!(s.models[0].model.id, "flash");
        assert_eq!(s.models[0].steps, Some(1));
        v.as_object_mut().unwrap().remove("cost");
        v.as_object_mut().unwrap().remove("steps");
        let s = parse(&v.to_string()).unwrap();
        assert_eq!((s.cost, s.steps), (None, None));
        assert_eq!(s.models[0].cost, Some(0.0)); // totals are not derived from limited rows
        v["steps"] = json!(0);
        v["models"] = json!([]);
        assert_eq!(parse(&v.to_string()).unwrap().steps, Some(0));
    }
    #[test]
    fn initial_status_has_no_snapshot_or_invented_counters() {
        let value = serde_json::to_value(Report::default()).unwrap();
        assert_eq!(value, json!({"state":"waiting", "updatedMs":0, "snapshot":null}));
    }
    #[test]
    fn rejects_invalid_numbers_ranges_and_shapes() {
        for path in ["/steps", "/sessions", "/tokens/input", "/tokens/cache/read", "/models/0/steps", "/models/0/tokens/output", "/cost", "/models/0/cost"] {
            for bad in [json!(-1), json!("0"), json!(1.5)] {
                if path.ends_with("cost") && bad == json!(1.5) { continue; }
                let mut v = sample();
                *v.pointer_mut(path).unwrap() = bad;
                assert!(parse(&v.to_string()).is_err(), "{path}: {v}");
            }
        }
        for raw in ["{}", "null", "not json", r#"{"range":{"from":20,"to":10}}"#,
            r#"{"range":{"from":0,"to":1},"cost":1e999}"#] {
            assert!(parse(raw).is_err());
        }
    }
}
