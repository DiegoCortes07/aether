//! DeepSeek spend since a given instant, read from the Gentle Shell session files.
//!
//! Every assistant message carries `usage: { input, output, cacheRead, cost: { total } }`. DeepSeek is
//! prepaid by API key, so the useful numbers are money and tokens, not a quota percentage. The caller
//! supplies `since_ms` (the UI knows its local midnight; Rust has no time zone) and this reader keeps one
//! incremental cursor per file, so repeated calls only parse what was appended.

use crate::linefeed::Cursor;
use crate::pi_watcher::{collect_jsonl, modified_ms};
use crate::timeutil::parse_iso_ms;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Upper bound on the files kept in memory (the newest are never dropped by this: it only stops a runaway tree).
const MAX_FILES: usize = 400;
/// Bytes read per file and call; a longer backlog is finished by the next call.
const MAX_ROUNDS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Row {
    ts: u64,
    input: u64,
    output: u64,
    cache_read: u64,
    cost_usd: f64,
}

struct Tracked {
    cursor: Cursor,
    rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spend {
    pub since_ms: u64,
    pub calls: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cost_usd: f64,
    /// Share of the prompt tokens served from DeepSeek's context cache: `cacheRead / (input + cacheRead)`.
    /// `None` when no prompt token was reported (never a made-up zero).
    pub cache_hit_percent: Option<f64>,
}

/// What the window asks for: the Gentle Shell sessions' spend plus what AETHER's own turns used.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(flatten)]
    pub spend: Spend,
    pub aether: crate::assistant_deepseek::SpendSnapshot,
    /// Unified usage of successful provider calls in this process and time window, including DeepSeek, grouped by provider
    /// and configured model. `coverage` gives contributing calls per field; a null sum means no data (zero coverage) or
    /// overflow (positive coverage). Legacy spend and diagnostics above are unchanged.
    pub providers: Vec<crate::assistant::usage::ProviderUsage>,
}

pub struct Reader {
    roots: Vec<PathBuf>,
    files: Mutex<HashMap<PathBuf, Tracked>>,
}

fn row_of(line: &str) -> Option<Row> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type")?.as_str()? != "message" {
        return None;
    }
    let m = v.get("message")?;
    if m.get("role")?.as_str()? != "assistant" {
        return None;
    }
    let provider = m.get("provider").and_then(Value::as_str).unwrap_or("");
    let model = m.get("model").and_then(Value::as_str).unwrap_or("");
    if provider != "deepseek" && !model.to_ascii_lowercase().starts_with("deepseek") {
        return None;
    }
    let u = m.get("usage")?;
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    // `cost` is an object with a `total` in current Gentle Shell; accept a bare number too.
    let cost_usd = match u.get("cost") {
        Some(Value::Object(c)) => c.get("total").and_then(Value::as_f64),
        Some(c) => c.as_f64(),
        None => None,
    }
    .filter(|c| c.is_finite() && *c >= 0.0)
    .unwrap_or(0.0);
    let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_iso_ms)?;
    Some(Row { ts, input: n("input"), output: n("output"), cache_read: n("cacheRead"), cost_usd })
}

impl Reader {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots, files: Mutex::new(HashMap::new()) }
    }

    pub fn default_roots() -> Self {
        Self::new(crate::pi_watcher::default_roots())
    }

    /// Totals of the DeepSeek messages stamped at or after `since_ms`.
    pub fn since(&self, since_ms: u64) -> Spend {
        let mut found = Vec::new();
        for root in &self.roots {
            collect_jsonl(root, 0, &mut found);
        }
        let mut files = self.files.lock().unwrap();
        for path in found {
            // A file untouched since `since_ms` cannot hold a newer message.
            if modified_ms(&path).is_some_and(|m| m < since_ms) {
                continue;
            }
            if !files.contains_key(&path) && files.len() >= MAX_FILES {
                continue;
            }
            let t = files.entry(path.clone()).or_insert_with(|| Tracked { cursor: Cursor::at_start(), rows: Vec::new() });
            let before = t.cursor.offset();
            if std::fs::metadata(&path).map(|m| m.len()).is_ok_and(|len| len < before) {
                t.rows.clear(); // truncated or replaced: the cursor restarts, so must the rows
            }
            for _ in 0..MAX_ROUNDS {
                let poll = t.cursor.poll(&path);
                t.rows.extend(poll.lines.iter().filter(|l| l.contains("\"usage\"")).filter_map(|l| row_of(l)));
                if !poll.grew {
                    break;
                }
            }
        }
        let mut s = Spend { since_ms, calls: 0, input: 0, output: 0, cache_read: 0, cost_usd: 0.0, cache_hit_percent: None };
        for r in files.values().flat_map(|t| t.rows.iter()).filter(|r| r.ts >= since_ms) {
            s.calls += 1;
            s.input += r.input;
            s.output += r.output;
            s.cache_read += r.cache_read;
            s.cost_usd += r.cost_usd;
        }
        let prompt = s.input + s.cache_read;
        if prompt > 0 {
            s.cache_hit_percent = Some(s.cache_read as f64 * 100.0 / prompt as f64);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("agent-radar-ds-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(p.join("sessions")).unwrap();
            Dir(p)
        }
        fn file(&self, name: &str) -> PathBuf {
            self.0.join("sessions").join(name)
        }
        fn reader(&self) -> Reader {
            Reader::new(vec![self.0.join("sessions")])
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // 2026-11-02T03:00:00Z
    const T0: u64 = 1_793_588_400_000;

    fn msg(ts: &str, provider: &str, usage: &str) -> String {
        format!(
            r#"{{"type":"message","timestamp":"{ts}","message":{{"role":"assistant","provider":"{provider}","model":"{provider}-flash","usage":{usage},"content":[]}}}}"#
        )
    }
    fn usage(input: u64, output: u64, cache: u64, cost: f64) -> String {
        format!(r#"{{"input":{input},"output":{output},"cacheRead":{cache},"cacheWrite":0,"cost":{{"total":{cost}}}}}"#)
    }
    fn append(path: &PathBuf, text: &str) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn sums_only_deepseek_messages_stamped_since_the_cut() {
        let d = Dir::new();
        let body = [
            msg("2026-11-02T02:00:00.000Z", "deepseek", &usage(500, 50, 0, 0.5)), // before the cut
            msg("2026-11-02T03:00:00.000Z", "deepseek", &usage(100, 20, 300, 0.25)),
            msg("2026-11-02T04:00:00.000Z", "deepseek", &usage(100, 30, 100, 0.125)),
            msg("2026-11-02T04:00:00.000Z", "openai-codex", &usage(9999, 9999, 9999, 99.0)),
        ]
        .join("\n");
        append(&d.file("a.jsonl"), &format!("{body}\n"));
        let s = d.reader().since(T0);
        assert_eq!((s.calls, s.input, s.output, s.cache_read), (2, 200, 50, 400));
        assert!((s.cost_usd - 0.375).abs() < 1e-9);
        // 400 cached of 600 prompt tokens.
        assert!((s.cache_hit_percent.unwrap() - 66.666_666).abs() < 1e-3);
        assert_eq!(s.since_ms, T0);
    }

    #[test]
    fn nothing_reported_is_none_not_zero_percent() {
        let d = Dir::new();
        let s = d.reader().since(T0);
        assert_eq!((s.calls, s.cost_usd), (0, 0.0));
        assert_eq!(s.cache_hit_percent, None);
    }

    #[test]
    fn calls_are_incremental_and_a_half_written_line_waits_for_its_newline() {
        let d = Dir::new();
        let p = d.file("a.jsonl");
        let r = d.reader();
        append(&p, &format!("{}\n", msg("2026-11-02T03:00:00.000Z", "deepseek", &usage(10, 1, 0, 0.1))));
        assert_eq!(r.since(T0).calls, 1);
        assert_eq!(r.since(T0).calls, 1, "asking again never counts a message twice");
        let second = msg("2026-11-02T03:05:00.000Z", "deepseek", &usage(10, 1, 0, 0.1));
        append(&p, &second[..40]);
        assert_eq!(r.since(T0).calls, 1, "a partial line is not a message yet");
        append(&p, &format!("{}\n", &second[40..]));
        let s = r.since(T0);
        assert_eq!(s.calls, 2);
        assert!((s.cost_usd - 0.2).abs() < 1e-9);
    }

    #[test]
    fn a_truncated_file_is_read_again_without_keeping_stale_rows() {
        let d = Dir::new();
        let p = d.file("a.jsonl");
        let r = d.reader();
        append(&p, &format!("{0}\n{0}\n", msg("2026-11-02T03:00:00.000Z", "deepseek", &usage(10, 1, 0, 1.0))));
        assert_eq!(r.since(T0).calls, 2);
        std::fs::write(&p, format!("{}\n", msg("2026-11-02T03:30:00.000Z", "deepseek", &usage(5, 1, 0, 0.5)))).unwrap();
        let s = r.since(T0);
        assert_eq!(s.calls, 1);
        assert!((s.cost_usd - 0.5).abs() < 1e-9);
    }

    #[test]
    fn files_untouched_since_the_cut_are_not_read() {
        let d = Dir::new();
        let p = d.file("old.jsonl");
        append(&p, &format!("{}\n", msg("2026-11-02T03:00:00.000Z", "deepseek", &usage(10, 1, 0, 1.0))));
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_millis(T0 - 86_400_000);
        std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(old).unwrap();
        assert_eq!(d.reader().since(T0).calls, 0);
    }

    #[test]
    fn a_bare_number_cost_missing_cost_and_garbage_never_break_the_sum() {
        let d = Dir::new();
        let lines = [
            msg("2026-11-02T03:00:00.000Z", "deepseek", r#"{"input":1,"output":1,"cacheRead":0,"cost":0.5}"#),
            msg("2026-11-02T03:01:00.000Z", "deepseek", r#"{"input":1,"output":1,"cacheRead":0}"#),
            msg("2026-11-02T03:02:00.000Z", "deepseek", r#"{"input":1,"output":1,"cacheRead":0,"cost":{"total":-3}}"#),
            "{not json".to_owned(),
            msg("not-a-date", "deepseek", &usage(1, 1, 0, 9.0)),
        ];
        append(&d.file("a.jsonl"), &format!("{}\n", lines.join("\n")));
        let s = d.reader().since(T0);
        assert_eq!(s.calls, 3);
        assert!((s.cost_usd - 0.5).abs() < 1e-9, "negative cost is ignored, a missing one is zero");
    }

    #[test]
    fn the_report_carries_aethers_own_spend_next_to_the_sessions() {
        let d = Dir::new();
        let log = crate::assistant_deepseek::SpendLog::new();
        log.add(5_000, crate::assistant_deepseek::Usage { cache_hit: 100, cache_miss: 50, output: 10 });
        let report = Report { spend: d.reader().since(T0), aether: log.snapshot(0), providers: log.usage_log().by_provider(0) };
        let v = serde_json::to_value(&report).unwrap();
        for k in ["sinceMs", "calls", "costUsd", "cacheHitPercent", "aether", "providers"] { assert!(v.get(k).is_some(), "missing {k}"); }
        let mut aether = v["aether"].as_object().unwrap().clone();
        assert_eq!(aether.remove("lastRequest"), Some(Value::Null), "legacy log rows have no diagnostics");
        assert_eq!(Value::Object(aether), serde_json::to_value(log.since(0)).unwrap());
        assert_eq!(v["providers"], serde_json::json!([]), "legacy-only spend is not provider usage");
        assert_eq!(v["aether"]["calls"], 1);
        assert_eq!(v["aether"]["input"], 150);
        assert_eq!(v["aether"]["output"], 10);
        assert_eq!(v["aether"]["cacheHit"], 100);
        assert!(v["aether"]["estUsd"].as_f64().is_some_and(|c| c > 0.0));
    }

    #[test]
    fn the_wire_shape_is_camel_case() {
        let d = Dir::new();
        let v = serde_json::to_value(d.reader().since(T0)).unwrap();
        for k in ["sinceMs", "calls", "input", "output", "cacheRead", "costUsd", "cacheHitPercent"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
    }
}
