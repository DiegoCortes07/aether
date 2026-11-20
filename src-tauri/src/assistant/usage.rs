//! One provider-agnostic account of what a model call used.
//!
//! Every provider reports a different subset (DeepSeek: hit and miss; Anthropic: reads and writes; Codex: cached input;
//! the CLIs and AGY: maybe nothing). `Usage` keeps each field as `Option`: `None` is "the provider did not say" and is
//! serialized as `null`; `Some(0)` is a reported zero. Sums never turn an unknown into a zero (`UsageTotals`).
//!
//! `input` is always the WHOLE prompt (cached or not), so `cache_read / input` is a hit rate for every provider: a
//! provider that reports uncached input apart (Anthropic) is added up by its parser. Only counts live here: no prompt,
//! no answer, no key and no provider text ever enters a row.

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Rows kept by one `UsageLog` (the oldest go first), like the DeepSeek spend log.
const LOG_ROWS: usize = 4000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// The whole prompt, cached tokens included.
    #[serde(rename = "inputTokens")]
    pub input: Option<u64>,
    #[serde(rename = "outputTokens")]
    pub output: Option<u64>,
    /// Prompt tokens served from the provider's cache.
    #[serde(rename = "cacheReadTokens")]
    pub cache_read: Option<u64>,
    /// Prompt tokens written to the cache (Anthropic's `cache_creation_input_tokens`). A miss is not a write.
    #[serde(rename = "cacheCreationTokens")]
    pub cache_write: Option<u64>,
    /// Prompt tokens NOT served from the cache.
    #[serde(rename = "cacheMissTokens")]
    pub cache_miss: Option<u64>,
    /// Wall time of the call as measured by AETHER, not by the provider.
    #[serde(rename = "elapsedMs")]
    pub elapsed_ms: Option<u64>,
}

impl Usage {
    /// Whether the provider reported at least one token count (the measured time does not count).
    pub fn reports_tokens(&self) -> bool {
        [self.input, self.output, self.cache_read, self.cache_write, self.cache_miss].iter().any(Option::is_some)
    }

    /// `cache_miss` as `input - cache_read` when the provider did not report one and both operands are known.
    pub fn with_derived_miss(mut self) -> Self {
        if self.cache_miss.is_none() {
            if let (Some(input), Some(read)) = (self.input, self.cache_read) { self.cache_miss = input.checked_sub(read); }
        }
        self
    }

    pub fn with_elapsed(mut self, elapsed_ms: u64) -> Self {
        if self.elapsed_ms.is_none() { self.elapsed_ms = Some(elapsed_ms); }
        self
    }
}

fn add(total: &mut Option<u64>, covered: &mut u64, part: Option<u64>) {
    if let Some(part) = part {
        *total = if *covered == 0 { Some(part) } else { total.and_then(|sum| sum.checked_add(part)) };
        *covered += 1;
    }
}

/// Number of calls contributing to each corresponding total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCoverage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    pub cache_miss_tokens: u64,
    pub elapsed_ms: u64,
}

/// A field with less coverage than `calls` is partial. A null sum with zero coverage is unknown;
/// with positive coverage it overflowed. `reported` counts calls contributing any token count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub calls: u64,
    pub reported: u64,
    #[serde(flatten)]
    pub usage: Usage,
    pub coverage: UsageCoverage,
    pub cache_hit_calls: u64,
    #[serde(skip)]
    paired_input: u128,
    #[serde(skip)]
    paired_read: u128,
}

impl UsageTotals {
    pub fn add(&mut self, u: &Usage) {
        self.calls += 1;
        if u.reports_tokens() { self.reported += 1; }
        add(&mut self.usage.input, &mut self.coverage.input_tokens, u.input);
        add(&mut self.usage.output, &mut self.coverage.output_tokens, u.output);
        add(&mut self.usage.cache_read, &mut self.coverage.cache_read_tokens, u.cache_read);
        add(&mut self.usage.cache_write, &mut self.coverage.cache_creation_tokens, u.cache_write);
        add(&mut self.usage.cache_miss, &mut self.coverage.cache_miss_tokens, u.cache_miss);
        add(&mut self.usage.elapsed_ms, &mut self.coverage.elapsed_ms, u.elapsed_ms);
        if let (Some(input), Some(read)) = (u.input, u.cache_read) {
            if input > 0 && read <= input {
                self.cache_hit_calls += 1;
                self.paired_input += u128::from(input);
                self.paired_read += u128::from(read);
            }
        }
    }

    /// Token-weighted cache hit rate across calls with a nonempty prompt and a valid paired cache read count.
    pub fn cache_hit_percent(&self) -> Option<f64> {
        (self.cache_hit_calls > 0).then(|| self.paired_read as f64 * 100.0 / self.paired_input as f64)
    }
}

/// One provider and model with what its calls used since a given instant.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub provider: String,
    pub model: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

struct Row { ts: u64, provider: String, model: String, usage: Usage }

/// Usage of successful provider calls, including DeepSeek: counts only, bounded, in memory.
#[derive(Default)]
pub struct UsageLog { rows: Mutex<Vec<Row>> }

impl UsageLog {
    pub fn record(&self, provider: &str, model: &str, ts: u64, usage: Usage) {
        let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        rows.push(Row { ts, provider: provider.to_owned(), model: model.to_owned(), usage });
        if rows.len() > LOG_ROWS {
            let extra = rows.len() - LOG_ROWS;
            rows.drain(..extra);
        }
    }

    /// One entry per provider and model that answered at or after `since_ms`, in name order. A provider without calls has none.
    pub fn by_provider(&self, since_ms: u64) -> Vec<ProviderUsage> {
        let rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        let mut per: BTreeMap<(&str, &str), UsageTotals> = BTreeMap::new();
        for row in rows.iter().filter(|r| r.ts >= since_ms) { per.entry((&row.provider, &row.model)).or_default().add(&row.usage); }
        per.into_iter().map(|((provider, model), totals)| ProviderUsage { provider: provider.to_owned(), model: model.to_owned(), totals }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: Option<u64>, output: Option<u64>, read: Option<u64>) -> Usage { Usage { input, output, cache_read: read, ..Usage::default() } }

    #[test]
    fn unknown_serializes_as_null_and_a_reported_zero_stays_zero() {
        let v = serde_json::to_value(Usage { input: Some(0), ..Usage::default() }).unwrap();
        assert_eq!(v, serde_json::json!({
            "inputTokens": 0, "outputTokens": null, "cacheReadTokens": null,
            "cacheCreationTokens": null, "cacheMissTokens": null, "elapsedMs": null,
        }));
    }

    #[test]
    fn sums_never_turn_an_unknown_into_zero_and_say_how_many_calls_reported() {
        let mut t = UsageTotals::default();
        t.add(&Usage::default().with_elapsed(10));
        assert_eq!((t.calls, t.reported), (1, 0));
        assert_eq!(t.usage.input, None, "nothing reported is not zero");
        assert_eq!(t.usage.elapsed_ms, Some(10));
        t.add(&usage(Some(100), Some(5), Some(60)));
        t.add(&usage(Some(100), None, Some(0)));
        assert_eq!((t.calls, t.reported), (3, 2));
        assert_eq!((t.usage.input, t.usage.output, t.usage.cache_read), (Some(200), Some(5), Some(60)));
        assert_eq!(t.usage.cache_write, None);
        assert!((t.cache_hit_percent().unwrap() - 30.0).abs() < 1e-9);
    }

    #[test]
    fn hit_rate_uses_only_valid_paired_rows() {
        let mut totals = UsageTotals::default();
        totals.add(&usage(Some(10), None, None));
        totals.add(&usage(None, None, Some(9)));
        let unpaired = totals.cache_hit_percent();
        totals.add(&usage(Some(10), None, Some(11)));
        let invalid = totals.cache_hit_percent();
        totals.add(&usage(Some(20), None, Some(5)));
        assert_eq!((unpaired, invalid, totals.cache_hit_percent()), (None, None, Some(25.0)));
    }

    #[test]
    fn an_overflowing_total_stays_unavailable_after_more_reports() {
        let mut totals = UsageTotals::default();
        for output in [Some(u64::MAX), Some(1), None, Some(0)] {
            totals.add(&usage(None, output, None));
        }
        assert_eq!(totals.usage.output, None);
        let json = serde_json::to_value(totals).unwrap();
        assert!(json["outputTokens"].is_null());
        assert_eq!(json["coverage"], serde_json::json!({
            "inputTokens": 0, "outputTokens": 3, "cacheReadTokens": 0,
            "cacheCreationTokens": 0, "cacheMissTokens": 0, "elapsedMs": 0,
        }));
    }

    #[test]
    fn a_hit_rate_needs_both_counts_and_a_prompt() {
        assert_eq!(UsageTotals::default().cache_hit_percent(), None);
        let mut only_input = UsageTotals::default();
        only_input.add(&usage(Some(10), None, None));
        assert_eq!(only_input.cache_hit_percent(), None);
        let mut empty_prompt = UsageTotals::default();
        empty_prompt.add(&usage(Some(0), None, Some(0)));
        assert_eq!(empty_prompt.cache_hit_percent(), None);
    }

    #[test]
    fn a_derived_miss_is_arithmetic_on_known_counts_and_never_overrides_a_reported_one() {
        assert_eq!(usage(Some(100), None, Some(70)).with_derived_miss().cache_miss, Some(30));
        assert_eq!(usage(Some(100), None, None).with_derived_miss().cache_miss, None);
        let reported = Usage { cache_miss: Some(5), ..usage(Some(100), None, Some(70)) };
        assert_eq!(reported.with_derived_miss().cache_miss, Some(5));
        assert_eq!(usage(Some(10), None, Some(11)).with_derived_miss().cache_miss, None);
    }

    #[test]
    fn the_log_groups_by_provider_and_model_since_the_cut_and_is_bounded() {
        let log = UsageLog::default();
        log.record("claude", "m1", 10, usage(Some(1), Some(1), None));
        log.record("claude", "m1", 20, usage(Some(2), Some(2), None));
        log.record("agy", "g", 20, Usage::default());
        log.record("claude", "m2", 5, usage(Some(9), None, None));
        let rows = log.by_provider(10);
        assert_eq!(rows.iter().map(|r| (r.provider.as_str(), r.model.as_str(), r.totals.calls)).collect::<Vec<_>>(), [("agy", "g", 1), ("claude", "m1", 2)]);
        assert_eq!(rows[1].totals.usage.input, Some(3));
        assert_eq!(rows[0].totals.usage.input, None);
        for i in 0..(LOG_ROWS as u64 + 5) { log.record("p", "m", 100 + i, Usage::default()); }
        assert_eq!(log.by_provider(0).iter().map(|r| r.totals.calls).sum::<u64>(), LOG_ROWS as u64);
    }

}
