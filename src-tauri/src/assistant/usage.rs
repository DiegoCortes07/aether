//! One provider-agnostic account of what a model call used.
//!
//! Every provider reports a different subset (DeepSeek: hit and miss; Anthropic: reads and writes; Codex: cached input;
//! the CLIs and AGY: maybe nothing). `Usage` keeps each field as `Option`: `None` is "the provider did not say" and is
//! serialized as `null`; `Some(0)` is a reported zero. Sums never turn an unknown into a zero (`UsageTotals`).
//!
//! `input` is always the WHOLE prompt (cached or not), so `cache_read / input` is a hit rate for every provider: a
//! provider that reports uncached input apart (Anthropic) is added up by its parser. Only counts live here: no prompt,
//! no answer, no key and no provider text ever enters a row.

use super::{Provider, ProviderReply};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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

/// Records successful, non-cancelled provider calls, before chat-envelope validation. Never wrap DeepSeek:
/// it already records both its legacy spend and unified usage.
pub struct Metered { inner: Arc<dyn Provider>, log: Arc<UsageLog>, sink: Option<CallSink> }

/// Told of every call the log counts, as it is counted: the provider, its model, when, and what the call used. It is
/// how a paid engine's spend is kept beyond this process (`persistence::spend`); counts only, like the log.
pub type CallSink = Arc<dyn Fn(&str, &str, u64, &Usage) + Send + Sync>;

impl Metered {
    pub fn wrap(inner: Arc<dyn Provider>, log: Arc<UsageLog>) -> Arc<dyn Provider> { Arc::new(Self { inner, log, sink: None }) }

    /// `wrap` that also tells `sink` of each counted call; a provider made from this one (`with_model`, `with_effort`) keeps it.
    pub fn wrap_with(inner: Arc<dyn Provider>, log: Arc<UsageLog>, sink: CallSink) -> Arc<dyn Provider> { Arc::new(Self { inner, log, sink: Some(sink) }) }

    fn rewrap(&self, inner: Arc<dyn Provider>) -> Arc<dyn Provider> { Arc::new(Self { inner, log: self.log.clone(), sink: self.sink.clone() }) }

    fn account(&self, started: Instant, stop: &AtomicBool, reply: Result<ProviderReply, super::AssistantError>) -> Result<ProviderReply, super::AssistantError> {
        reply.map(|mut reply| {
            if stop.load(Ordering::SeqCst) { return reply; }
            let usage = reply.usage.unwrap_or_default().with_elapsed(started.elapsed().as_millis() as u64);
            let (name, model, now) = (self.inner.name(), self.inner.model(), crate::deepseek_balance::now_ms());
            self.log.record(name, &model, now, usage);
            if let Some(sink) = &self.sink { sink(name, &model, now, &usage); }
            reply.usage = Some(usage);
            reply
        })
    }
}

impl Provider for Metered {
    fn name(&self) -> &'static str { self.inner.name() }
    fn model(&self) -> String { self.inner.model() }
    fn readiness(&self) -> Result<(), String> { self.inner.readiness() }
    fn effort(&self) -> Option<String> { self.inner.effort() }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> { self.inner.with_model(model).map(|p| self.rewrap(p)) }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> { self.inner.with_effort(effort).map(|p| self.rewrap(p)) }
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> { self.inner.native_search() }

    /// The inner provider's native runner, counting each answered request the way `account` counts an envelope call: once in
    /// the log and once in the sink. A native turn therefore adds no row of its own for these engines (`record_native_run`).
    fn native_runner(&self) -> Option<super::native_api::ApiNativeRunner> {
        let (name, log, sink) = (self.inner.name(), self.log.clone(), self.sink.clone());
        self.inner.native_runner().map(|runner| runner.with_call_hook(Arc::new(move |model: &str, usage: &Usage| {
            let now = crate::deepseek_balance::now_ms();
            log.record(name, model, now, *usage);
            if let Some(sink) = &sink { sink(name, model, now, usage); }
        })))
    }

    /// A native turn of a CLI engine counts like one envelope call of it (`account`): the same log entry (provider and
    /// configured model) and sink, once for the whole turn.
    fn meter_native_turn(&self, usage: &Usage, elapsed_ms: u64) {
        let usage = usage.with_elapsed(elapsed_ms);
        let (name, model, now) = (self.inner.name(), self.inner.model(), crate::deepseek_balance::now_ms());
        self.log.record(name, &model, now, usage);
        if let Some(sink) = &self.sink { sink(name, &model, now, &usage); }
    }

    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &super::Limits) -> Result<ProviderReply, super::AssistantError> {
        let started = Instant::now();
        self.account(started, stop, self.inner.run(prompt, stop, limits))
    }

    fn run_streaming(&self, prompt: &str, stop: &AtomicBool, limits: &super::Limits, on_delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, super::AssistantError> {
        let started = Instant::now();
        self.account(started, stop, self.inner.run_streaming(prompt, stop, limits, on_delta))
    }

    fn takes_images(&self) -> bool { self.inner.takes_images() }

    // Forwarded, or the trait default would send the text-only fallback even to a provider that sees images.
    fn run_streaming_with_images(&self, prompt: &str, images: &[crate::aether::images::ImageInput], stop: &AtomicBool, limits: &super::Limits, on_delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, super::AssistantError> {
        let started = Instant::now();
        self.account(started, stop, self.inner.run_streaming_with_images(prompt, images, stop, limits, on_delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{AssistantError, Limits};
    use std::sync::atomic::Ordering;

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

    struct Canned { model: String, reply: Option<ProviderReply> }
    impl Provider for Canned {
        fn name(&self) -> &'static str { "canned" }
        fn model(&self) -> String { self.model.clone() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Canned { model: model.into(), reply: self.reply.clone().map(|r| ProviderReply { model: model.into(), ..r }) }))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            self.reply.clone().ok_or_else(|| AssistantError::new("provider", "falló"))
        }
    }

    fn reply(usage: Option<Usage>) -> ProviderReply { ProviderReply { response: "{\"say\":\"x\"}".into(), model: "m".into(), usage } }

    #[test]
    fn a_metered_provider_counts_successful_calls_with_their_usage_and_measured_time() {
        let log = Arc::new(UsageLog::default());
        let stop = AtomicBool::new(false);
        let p = Metered::wrap(Arc::new(Canned { model: "m".into(), reply: Some(reply(Some(usage(Some(10), Some(2), Some(4))))) }), log.clone());
        let got = p.run("p", &stop, &Limits::default()).unwrap();
        assert_eq!(got.response, "{\"say\":\"x\"}");
        assert!(got.usage.unwrap().elapsed_ms.is_some());
        let rows = log.by_provider(0);
        assert_eq!((rows[0].provider.as_str(), rows[0].totals.calls, rows[0].totals.usage.cache_read), ("canned", 1, Some(4)));
        // `with_model` keeps the accounting: the new provider writes to the same log under its own model.
        let other = p.with_model("m2").unwrap();
        other.run("p", &stop, &Limits::default()).unwrap();
        assert_eq!(log.by_provider(0).iter().map(|r| r.model.as_str()).collect::<Vec<_>>(), ["m", "m2"]);
        assert!(!stop.load(Ordering::SeqCst));
    }

    // odd/tasks/chat-envelope-direct-apis-spend-prompt.md S3: the spend of a paid engine is kept through this sink.
    #[test]
    fn a_sink_is_told_of_each_counted_call_and_of_none_that_failed_or_was_cancelled() {
        let log = Arc::new(UsageLog::default());
        let seen: Arc<Mutex<Vec<(String, String, Usage)>>> = Arc::default();
        let told = seen.clone();
        let sink: CallSink = Arc::new(move |provider, model, _, usage| told.lock().unwrap().push((provider.into(), model.into(), *usage)));
        let stop = AtomicBool::new(false);
        let p = Metered::wrap_with(Arc::new(Canned { model: "m".into(), reply: Some(reply(Some(usage(Some(10), Some(2), Some(4))))) }), log.clone(), sink.clone());
        p.run("p", &stop, &Limits::default()).unwrap();
        // The provider `/model` switches to keeps telling the same sink, under its own model.
        p.with_model("m2").unwrap().run("p", &stop, &Limits::default()).unwrap();
        let calls = seen.lock().unwrap().clone();
        assert_eq!(calls.iter().map(|(p, m, u)| (p.as_str(), m.as_str(), u.input, u.output)).collect::<Vec<_>>(),
            [("canned", "m", Some(10), Some(2)), ("canned", "m2", Some(10), Some(2))]);
        assert_eq!(log.by_provider(0).iter().map(|r| r.totals.calls).sum::<u64>(), 2, "the log counts the very same calls");
        // A failed call and a cancelled one reach neither the log nor the sink.
        let failed = Metered::wrap_with(Arc::new(Canned { model: "m".into(), reply: None }), log.clone(), sink.clone());
        assert!(failed.run("p", &stop, &Limits::default()).is_err());
        stop.store(true, Ordering::SeqCst);
        p.run("p", &stop, &Limits::default()).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    struct LateSuccess;
    impl Provider for LateSuccess {
        fn name(&self) -> &'static str { "late" }
        fn model(&self) -> String { "configured".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, stop: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            stop.store(true, Ordering::SeqCst);
            Ok(reply(None))
        }
    }

    #[test]
    fn late_success_is_forwarded_exactly_without_accounting() {
        let log = Arc::new(UsageLog::default());
        let provider = Metered::wrap(Arc::new(LateSuccess), log.clone());
        let got = provider.run("fixture", &AtomicBool::new(false), &Limits::default()).unwrap();
        assert_eq!((got, log.by_provider(0)), (reply(None), vec![]));
    }

    #[derive(Clone)]
    struct StreamModel { model: String, effort: Option<String> }
    impl Provider for StreamModel {
        fn name(&self) -> &'static str { "fixture" }
        fn model(&self) -> String { self.model.clone() }
        fn readiness(&self) -> Result<(), String> { Err("fixture offline".into()) }
        fn effort(&self) -> Option<String> { self.effort.clone() }
        fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Self { model: model.into(), ..self.clone() }))
        }
        fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Self { effort: Some(effort.into()), ..self.clone() }))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            Err(AssistantError::new("provider", "non-streaming fixture failure"))
        }
        fn run_streaming(&self, _: &str, _: &AtomicBool, _: &Limits, on_delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
            on_delta("one");
            on_delta("two");
            Ok(ProviderReply { model: "untrusted reply model".into(), ..reply(None) })
        }
    }

    struct SeesImages;
    impl Provider for SeesImages {
        fn name(&self) -> &'static str { "fixture" }
        fn model(&self) -> String { "m".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { Ok(reply(None)) }
        fn run_streaming_with_images(&self, prompt: &str, images: &[crate::aether::images::ImageInput], _: &AtomicBool, _: &Limits, on_delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
            on_delta(&format!("{prompt}|{}", images.len()));
            Ok(reply(None))
        }
    }

    #[test]
    fn the_meter_hands_the_images_to_the_provider_it_wraps_and_counts_the_call() {
        let log = Arc::new(UsageLog::default());
        let p = Metered::wrap(Arc::new(SeesImages), log.clone());
        let image = crate::aether::images::ImageInput { media_type: "image/png", bytes: vec![1, 2, 3] };
        let mut seen = String::new();
        p.run_streaming_with_images("mira", &[image], &AtomicBool::new(false), &Limits::default(), &mut |s| seen.push_str(s)).unwrap();
        assert_eq!(seen, "mira|1", "the images reach the wrapped provider, not the text-only default");
        assert_eq!(log.by_provider(0).len(), 1);
    }

    #[test]
    fn streaming_rebuilds_preserve_callbacks_and_count_once_under_the_configured_model() {
        let log = Arc::new(UsageLog::default());
        let p = Metered::wrap(Arc::new(StreamModel { model: "original".into(), effort: None }), log.clone());
        let chosen = p.with_model("rebuilt").unwrap().with_effort("high").unwrap();
        assert_eq!((p.model(), p.effort()), ("original".into(), None));
        assert_eq!(chosen.effort().as_deref(), Some("high"));
        assert_eq!(chosen.readiness(), Err("fixture offline".into()));
        let stop = AtomicBool::new(false);
        assert_eq!(chosen.run("fixture", &stop, &Limits::default()).unwrap_err().message, "non-streaming fixture failure");
        assert!(log.by_provider(0).is_empty());
        let mut chunks = Vec::new();
        let result = chosen.run_streaming("fixture", &stop, &Limits::default(), &mut |s| chunks.push(s.to_owned())).unwrap();
        assert_eq!(chunks, ["one", "two"]);
        assert_eq!(result.model, "untrusted reply model");
        assert!(result.usage.unwrap().elapsed_ms.is_some());
        assert_eq!(log.by_provider(0).into_iter().map(|r| (r.model, r.totals.calls)).collect::<Vec<_>>(), [("rebuilt".into(), 1)]);
    }

    #[test]
    fn a_failed_answer_is_not_counted_and_a_reply_without_usage_is_a_call_with_no_tokens() {
        let log = Arc::new(UsageLog::default());
        let stop = AtomicBool::new(false);
        let failing = Metered::wrap(Arc::new(Canned { model: "m".into(), reply: None }), log.clone());
        assert_eq!(failing.run("p", &stop, &Limits::default()).unwrap_err().code, "provider");
        assert!(log.by_provider(0).is_empty());
        let silent = Metered::wrap(Arc::new(Canned { model: "m".into(), reply: Some(reply(None)) }), log.clone());
        silent.run("p", &stop, &Limits::default()).unwrap();
        let rows = log.by_provider(0);
        assert_eq!((rows[0].totals.calls, rows[0].totals.reported, rows[0].totals.usage.input), (1, 0, None));
    }

    /// A provider with a native runner, like the API engines (the runner is never started here).
    struct Api { model: String }
    impl Provider for Api {
        fn name(&self) -> &'static str { "api-fixture" }
        fn model(&self) -> String { self.model.clone() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> { Some(Arc::new(Api { model: model.into() })) }
        fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> {
            Some(crate::assistant::native_api::ApiNativeRunner::new(crate::assistant::native_api::Wire::OpenAi, Arc::new(|| None), "http://127.0.0.1:9/", &self.model, None))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { Err(AssistantError::new("provider", "falló")) }
    }

    #[test]
    fn a_metered_provider_forwards_its_native_runner_and_each_request_counts_once_in_the_log_and_the_sink() {
        let (log, told) = (Arc::new(UsageLog::default()), Arc::new(Mutex::new(Vec::new())));
        let sink: CallSink = { let told = told.clone(); Arc::new(move |p: &str, m: &str, _ts: u64, u: &Usage| told.lock().unwrap().push((p.to_owned(), m.to_owned(), u.input, u.output))) };
        let p = Metered::wrap_with(Arc::new(Api { model: "m".into() }), log.clone(), sink);
        // A provider rebuilt from it (`/model`, `/effort`) keeps the accounting.
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let second = heard.clone();
        // A second listener hears every request too, and the log still counts each one once.
        let runner = p.with_model("m2").unwrap().native_runner().expect("the wrapper forwards the runner")
            .with_call_hook(Arc::new(move |model: &str, usage: &Usage| second.lock().unwrap().push((model.to_owned(), usage.input))));
        runner.report_call("m2", &usage(Some(100), Some(20), Some(40)));
        runner.report_call("m2", &usage(Some(7), Some(1), None));
        assert_eq!(*heard.lock().unwrap(), [("m2".to_owned(), Some(100)), ("m2".to_owned(), Some(7))]);
        assert_eq!(*told.lock().unwrap(), [("api-fixture".to_owned(), "m2".to_owned(), Some(100), Some(20)), ("api-fixture".to_owned(), "m2".to_owned(), Some(7), Some(1))], "the sink hears each request once");
        let rows = log.by_provider(0);
        assert_eq!((rows.len(), rows[0].provider.as_str(), rows[0].model.as_str(), rows[0].totals.calls, rows[0].totals.usage.input), (1, "api-fixture", "m2", 2, Some(107)));
        // Without a sink (no database) the log alone counts, and a provider with no native runner stays without one.
        let log = Arc::new(UsageLog::default());
        Metered::wrap(Arc::new(Api { model: "m".into() }), log.clone()).native_runner().unwrap().report_call("m", &usage(Some(1), Some(1), None));
        assert_eq!(log.by_provider(0)[0].totals.calls, 1);
        assert!(Metered::wrap(Arc::new(Canned { model: "m".into(), reply: None }), log).native_runner().is_none());
    }
}
