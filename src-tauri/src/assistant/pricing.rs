//! What a call to a direct API costs, from the token counts the provider reported and its public list prices.
//!
//! Only the two engines billed to the user's own API key are priced (`anthropic-api`, `openai-api`): the CLI engines
//! run on a subscription, and DeepSeek prices itself (`assistant_deepseek`). Neither Anthropic nor OpenAI lets a
//! standard API key read its balance or its bill, so this estimate is the only spend figure AETHER can show without
//! an administrator key. It is an estimate: list prices change, and a model that is not in the table has no price.
//!
//! The tables are STATIC, like `models.rs`. To refresh them, read the two pricing pages named below and edit the
//! arrays; `docs/aether-providers.md` says how.

use super::registry;
use super::usage::Usage;

/// Prices in US dollars per million tokens, which is also micro-dollars per token.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Price {
    /// Prompt tokens that were neither read from nor written to the cache.
    input: f64,
    /// Prompt tokens read from the cache.
    cache_read: f64,
    /// Prompt tokens written to the cache.
    cache_write: f64,
    output: f64,
    /// A prompt longer than this many tokens is billed at the `long` prices.
    long_from: u64,
    long: [f64; 4],
}

/// Anthropic: 5-minute cache writes cost 1.25 times the input price.
const fn anthropic(input: f64, cache_read: f64, output: f64) -> Price {
    Price { input, cache_read, cache_write: input * 1.25, output, long_from: u64::MAX, long: [0.0; 4] }
}

/// OpenAI: no price for writing to the cache; a prompt over 272K tokens is billed at the long-context prices.
const fn openai(input: f64, cache_read: f64, output: f64, long: [f64; 3]) -> Price {
    Price { input, cache_read, cache_write: input, output, long_from: 272_000, long: [long[0], long[1], long[0], long[2]] }
}

/// Anthropic's model prices as listed on 2026-11-03 (https://platform.claude.com/docs/en/about-claude/pricing); a
/// cache read is 0.1 times the input price where the page lists no other figure.
const ANTHROPIC: [(&str, Price); 14] = [
    ("claude-sonnet-5-5", anthropic(2.0, 0.10, 10.0)),
    ("claude-opus-5-6", anthropic(4.0, 0.20, 20.0)),
    ("claude-opus-5-5", anthropic(4.0, 0.20, 20.0)),
    ("claude-fable-5-2", anthropic(8.0, 0.20, 40.0)),
    // Up to 100K prompt tokens; beyond that the whole request is billed at the higher prices.
    ("claude-haiku-5-5", Price { long_from: 100_000, long: [0.50, 0.05, 0.625, 2.50], ..anthropic(0.10, 0.01, 0.50) }),
    ("claude-fable-5-1", anthropic(10.0, 1.0, 50.0)),
    ("claude-fable-5", anthropic(10.0, 1.0, 50.0)),
    ("claude-opus-5", anthropic(5.0, 0.50, 25.0)),
    ("claude-sonnet-5", anthropic(2.0, 0.20, 10.0)),
    ("claude-opus-4-8", anthropic(5.0, 0.50, 25.0)),
    ("claude-opus-4-7", anthropic(5.0, 0.50, 25.0)),
    ("claude-opus-4-6", anthropic(5.0, 0.50, 25.0)),
    ("claude-sonnet-4-6", anthropic(3.0, 0.30, 15.0)),
    ("claude-opus-4-5-20251101", anthropic(5.0, 0.50, 25.0)),
];

/// OpenAI's standard prices, read on 2026-11-22 from https://developers.openai.com/api/docs/pricing.
const OPENAI: [(&str, Price); 11] = [
    ("gpt-6.1-sol", openai(2.0, 0.10, 10.0, [4.0, 0.20, 15.0])),
    ("gpt-6.2-sol", openai(2.0, 0.10, 10.0, [4.0, 0.20, 15.0])),
    ("gpt-6.2-astra", openai(8.0, 0.40, 40.0, [16.0, 0.80, 60.0])),
    // Standard, with 30-minute cache writes (2026-12-20): https://developers.openai.com/api/docs/models/gpt-6.3-astra
    ("gpt-6.3-astra", Price {
        input: 8.0, cache_read: 0.40, cache_write: 10.0, output: 40.0,
        long_from: 272_000, long: [16.0, 0.80, 20.0, 60.0],
    }),
    ("gpt-6-astra", openai(10.0, 1.0, 50.0, [20.0, 2.0, 75.0])),
    ("gpt-6.1-terra", openai(1.0, 0.05, 5.0, [2.0, 0.10, 7.5])),
    ("gpt-6-sol", openai(2.0, 0.20, 10.0, [4.0, 0.40, 15.0])),
    ("gpt-6-luna", openai(0.10, 0.01, 0.50, [0.20, 0.02, 0.75])),
    ("gpt-5.6-sol", openai(4.0, 0.40, 20.0, [8.0, 0.80, 30.0])),
    ("gpt-5.6-terra", openai(2.0, 0.20, 12.0, [4.0, 0.40, 18.0])),
    ("gpt-5.6-luna", openai(0.20, 0.02, 1.20, [0.40, 0.04, 1.80])),
];

/// Which list prices an engine's calls are costed with (`registry::EngineInfo::prices`): the tables stay private to this file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceList { None, Anthropic, OpenAi }

fn price_list(provider: &str) -> PriceList {
    registry::get(provider).map_or(PriceList::None, |e| e.prices)
}

fn price(provider: &str, model: &str) -> Option<Price> {
    let table: &[(&str, Price)] = match price_list(provider) {
        PriceList::Anthropic => &ANTHROPIC,
        PriceList::OpenAi => &OPENAI,
        PriceList::None => return None,
    };
    table.iter().find(|(name, _)| *name == model).map(|(_, price)| *price)
}

/// The engines whose calls are billed to the user's own API key and therefore have a spend to show.
pub fn is_priced(provider: &str) -> bool { price_list(provider) != PriceList::None }

/// What one call cost, in millionths of a US dollar. `None` when it cannot be known: the model has no listed price, or
/// the provider did not report the output or the size of the prompt. An unknown is never counted as zero.
pub fn cost_micro_usd(provider: &str, model: &str, usage: &Usage) -> Option<u64> {
    cost_at(price(provider, model)?, usage, 0, true)
}

/// What a call would cost at the public list price of its model, whoever served it: how a subscription's answers are
/// compared with a paid key's. It is never a charge. The model is found by name (`Claude Opus 5.5`, `claude-opus-5-5`), and
/// `None` means the tables do not list it or a count is missing. `hour_writes` is the part of the cache writes kept for an
/// hour, listed at 2 times the input price (https://platform.claude.com/docs/en/build-with-claude/prompt-caching).
/// `one_call` is false when `usage` adds up several calls: how long each prompt was is not known, so the long-prompt
/// prices are left out.
pub fn list_cost_micro_usd(model: &str, usage: &Usage, hour_writes: u64, one_call: bool) -> Option<u64> {
    let (name, _) = super::model_name::parse(model)?;
    let found = ANTHROPIC.iter().chain(&OPENAI).find(|(id, _)| super::model_name::parse(id).is_some_and(|(n, _)| n == name));
    cost_at(found?.1, usage, hour_writes, one_call)
}

fn cost_at(price: Price, usage: &Usage, hour_writes: u64, one_call: bool) -> Option<u64> {
    let output = usage.output?;
    let write = usage.cache_write.unwrap_or(0);
    // `cache_miss` is the prompt that was not read from the cache, writes included. What was read is the count the
    // provider gave, or the rest of the prompt; with neither, part of the prompt has no known size and so no price.
    let (plain, read) = match (usage.cache_miss, usage.input, usage.cache_read) {
        (Some(miss), _, Some(read)) => (miss.saturating_sub(write), read),
        (Some(miss), Some(input), None) => (miss.saturating_sub(write), input.saturating_sub(miss)),
        (Some(_), None, None) | (None, None, _) => return None,
        // No cache counts at all: the whole prompt at the input price, which is the most it can have cost.
        (None, Some(input), read) => (input.saturating_sub(read.unwrap_or(0)).saturating_sub(write), read.unwrap_or(0)),
    };
    let prompt = plain.saturating_add(read).saturating_add(write);
    let [input, cache_read, cache_write, out] = if one_call && prompt > price.long_from { price.long } else { [price.input, price.cache_read, price.cache_write, price.output] };
    let kept = hour_writes.min(write) as f64 * (2.0 * input - cache_write).max(0.0);
    let cost = plain as f64 * input + read as f64 * cache_read + write as f64 * cache_write + kept + output as f64 * out;
    Some(cost.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: Option<u64>, read: Option<u64>, write: Option<u64>, miss: Option<u64>, output: Option<u64>) -> Usage {
        Usage { input, output, cache_read: read, cache_write: write, cache_miss: miss, elapsed_ms: None }
    }

    #[test]
    fn an_anthropic_call_is_priced_by_plain_input_cache_reads_cache_writes_and_output() {
        // As the Anthropic parser reports it: 3 uncached + 5 written = 8 missed, 7 read, 15 in all.
        let u = usage(Some(15), Some(7), Some(5), Some(8), Some(11));
        // 3 × 2.00 + 7 × 0.10 + 5 × 2.50 + 11 × 10.00 = 129.2 millionths of a dollar.
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &u), Some(129));
        // A million tokens each way at Opus 5.5 prices: 4 + 20 dollars.
        let big = usage(Some(1_000_000), Some(0), Some(0), Some(1_000_000), Some(1_000_000));
        assert_eq!(cost_micro_usd("anthropic-api", "claude-opus-5-5", &big), Some(24_000_000));
    }

    #[test]
    fn an_openai_call_is_priced_by_uncached_input_cached_input_and_output() {
        // As the OpenAI parser reports it: no cache-write count, the miss derived from input less cached.
        let u = usage(Some(1000), Some(400), None, Some(600), Some(200));
        // 600 × 2.00 + 400 × 0.10 + 200 × 10.00
        assert_eq!(cost_micro_usd("openai-api", "gpt-6.1-sol", &u), Some(3240));
        // No cached count at all: the whole prompt is plain input.
        assert_eq!(cost_micro_usd("openai-api", "gpt-6.1-sol", &usage(Some(1000), None, None, None, Some(200))), Some(4000));
    }

    #[test]
    fn astra_63_switches_the_whole_request_to_long_prices_above_272k() {
        let estimate = |tokens| {
            let u = usage(Some(tokens), Some(900), Some(100), None, Some(1000));
            cost_micro_usd("openai-api", "gpt-6.3-astra", &u)
        };
        // Plain input + cached input + standard 30-minute writes + output.
        assert_eq!(estimate(272_000), Some(271_000 * 8 + 360 + 100 * 10 + 1000 * 40));
        assert_eq!(estimate(272_001), Some(271_001 * 16 + 720 + 100 * 20 + 1000 * 60));
    }

    #[test]
    fn a_long_prompt_is_billed_at_the_long_context_prices() {
        let long = usage(Some(300_000), Some(0), None, Some(300_000), Some(1000));
        assert_eq!(cost_micro_usd("openai-api", "gpt-6.1-sol", &long), Some(300_000 * 4 + 1000 * 15));
        let haiku = usage(Some(200_000), Some(0), Some(0), Some(200_000), Some(1000));
        assert_eq!(cost_micro_usd("anthropic-api", "claude-haiku-5-5", &haiku), Some(100_000 + 2500));
        let short = usage(Some(100_000), Some(0), Some(0), Some(100_000), Some(1000));
        assert_eq!(cost_micro_usd("anthropic-api", "claude-haiku-5-5", &short), Some(10_000 + 500));
    }

    #[test]
    fn the_list_price_follows_the_model_whoever_served_it() {
        let u = usage(Some(15), Some(7), Some(5), None, Some(11));
        let api = cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &u);
        for name in ["claude-sonnet-5-5", "Claude Sonnet 5.5", "claude-bridge/claude-sonnet-5-5"] {
            assert_eq!(list_cost_micro_usd(name, &u, 0, true), api, "{name}");
        }
        // 5 writes kept for an hour cost 4.00 each, not 2.50.
        assert_eq!(list_cost_micro_usd("claude-sonnet-5-5", &u, 5, true), Some(137));
        assert_eq!(list_cost_micro_usd("Gemini 4 Neon", &u, 0, true), None, "a model without a listed price");
        assert_eq!(list_cost_micro_usd("claude-sonnet-5-5", &usage(None, None, None, None, Some(5)), 0, true), None);
    }

    #[test]
    fn a_sum_of_calls_is_not_taken_for_one_long_prompt() {
        let u = usage(Some(300_000), Some(0), None, None, Some(1000));
        assert_eq!(list_cost_micro_usd("gpt-6.1-sol", &u, 0, true), Some(300_000 * 4 + 1000 * 15));
        assert_eq!(list_cost_micro_usd("gpt-6.1-sol", &u, 0, false), Some(300_000 * 2 + 1000 * 10));
    }

    #[test]
    fn what_cannot_be_known_has_no_price_and_is_never_zero() {
        let known = usage(Some(10), Some(0), Some(0), Some(10), Some(5));
        assert_eq!(cost_micro_usd("anthropic-api", "a-model-typed-by-hand", &known), None, "a model outside the table");
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &usage(Some(10), None, None, None, None)), None, "no output count");
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &usage(None, Some(1), None, None, Some(5))), None, "no prompt size");
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &Usage::default()), None);
        // Anthropic reported what missed and what was written but not what was read: the read part has no known size.
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &usage(None, None, Some(300), Some(1500), Some(900))), None);
        // The same call with the whole prompt known: the read part is the rest of it (2000 − 1500).
        assert_eq!(cost_micro_usd("anthropic-api", "claude-sonnet-5-5", &usage(Some(2000), None, Some(300), Some(1500), Some(900))),
            Some((1200.0 * 2.0 + 500.0 * 0.10 + 300.0 * 2.5 + 900.0 * 10.0) as u64));
        // The CLI engines run on a subscription and DeepSeek prices itself: none of them is priced here.
        for provider in ["claude", "openai", "agy", "deepseek"] {
            assert_eq!(cost_micro_usd(provider, "claude-sonnet-5-5", &known), None, "{provider}");
            assert!(!is_priced(provider));
        }
        assert!(is_priced("anthropic-api") && is_priced("openai-api"));
    }

    #[test]
    fn every_model_of_the_two_direct_api_tables_has_a_price() {
        for engine in ["anthropic-api", "openai-api"] {
            for model in crate::assistant::models::names(engine) {
                assert!(price(engine, model).is_some(), "{engine} {model} is offered by /model but has no price");
            }
        }
    }
}
