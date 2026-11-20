//! The one real-API smoke for E-13 (P0-2): ten sequential turns, `#[ignore]`d and gated by `AETHER_LIVE_DEEPSEEK=1`.
//! It prints only numbers and fixed sentences: never the key, a header, the request body, the prompt or the answer.

use super::Usage;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// A hard ceiling on real requests; the loop and the counter assertion both use it.
const MAX_TURNS: usize = 10;
const MAX_TOKENS_LIVE: u64 = 200;

/// Outcome of one turn: `Err` carries a fixed code (an `AssistantError::code` or one of this file's own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome { Ok, Err(&'static str) }

/// Nearest-rank percentile (`p` in 0..=100). `sorted_ms` MUST be sorted ascending: that is the caller's duty.
/// Empty input gives 0.
fn percentile(sorted_ms: &[u64], p: f64) -> u64 {
    let n = sorted_ms.len();
    if n == 0 { return 0; }
    let rank = ((p * n as f64 / 100.0).ceil() as usize).clamp(1, n);
    sorted_ms[rank - 1]
}

/// One result row. It has no key, header or body parameter, so none can leak through it.
fn report_line(turn: usize, latency_ms: u64, outcome: Outcome, usage: Usage) -> String {
    let word = match outcome { Outcome::Ok => "ok".to_owned(), Outcome::Err(code) => format!("error:{code}") };
    format!("turn {turn:>2} | {latency_ms:>6} ms | {word} | hit {} miss {} out {}", usage.cache_hit, usage.cache_miss, usage.output)
}

/// E-13 is cut down (`recortado`) only when p50 <= 2.0 s and p95 <= 4.0 s.
fn verdict(p50_ms: u64, p95_ms: u64) -> &'static str {
    if p50_ms <= 2000 && p95_ms <= 4000 { "recortado" } else { "desbloquear-E-13" }
}

#[test]
fn percentile_is_nearest_rank() {
    assert_eq!(percentile(&[], 50.0), 0);
    assert_eq!(percentile(&[7], 50.0), 7);
    assert_eq!(percentile(&[7], 95.0), 7);
    let ten: Vec<u64> = (1..=10).map(|i| i * 100).collect();
    assert_eq!(percentile(&ten, 50.0), 500, "rank ceil(0.5*10)=5");
    assert_eq!(percentile(&ten, 95.0), 1000, "rank ceil(0.95*10)=10");
    assert_eq!(percentile(&ten, 100.0), 1000);
    assert_eq!(percentile(&ten, 0.0), 100, "rank never drops below 1");
    let twenty: Vec<u64> = (1..=20).collect();
    assert_eq!(percentile(&twenty, 95.0), 19, "rank ceil(0.95*20)=19, not 20");
    assert_eq!(percentile(&[5, 5, 5, 9], 50.0), 5, "ties");
    assert_eq!(percentile(&[5, 5, 9, 9], 75.0), 9);
    // Against exact integer arithmetic for every size up to 400: the float formula must never round a rank up.
    for n in 1..=400usize {
        let values: Vec<u64> = (1..=n as u64).collect();
        for p in [50usize, 95] {
            let rank = (p * n).div_ceil(100).clamp(1, n);
            assert_eq!(percentile(&values, p as f64), rank as u64, "p{p} of {n}");
        }
    }
}

#[test]
fn verdict_has_exact_boundaries() {
    assert_eq!(verdict(2000, 4000), "recortado");
    assert_eq!(verdict(0, 0), "recortado");
    assert_eq!(verdict(2001, 4000), "desbloquear-E-13");
    assert_eq!(verdict(2000, 4001), "desbloquear-E-13");
    assert_eq!(verdict(5000, 9000), "desbloquear-E-13");
}

#[test]
fn a_report_line_is_only_numbers_and_fixed_words() {
    let u = Usage { cache_hit: 480, cache_miss: 120, output: 31 };
    assert_eq!(report_line(3, 1234, Outcome::Ok, u), "turn  3 |   1234 ms | ok | hit 480 miss 120 out 31");
    let bad = report_line(10, 30000, Outcome::Err("timeout"), Usage::default());
    assert_eq!(bad, "turn 10 |  30000 ms | error:timeout | hit 0 miss 0 out 0");
    for line in [report_line(1, 1, Outcome::Ok, u), bad] {
        assert!(line.chars().all(|c| c.is_ascii_alphanumeric() || " |:_".contains(c)), "{line}");
    }
}

const PREFIX: &str = "You are AETHER's status voice for a developer who watches several coding agents at once. \
Be brief, concrete and calm. Never invent facts about the agents; if you do not know, say so in one sentence. \
Answer in Spanish. Do not use markdown, lists or emojis. Keep the whole answer under 25 words. \
Reply with ONE json object and nothing else, exactly of the form {\"say\":\"<your answer>\",\"calls\":[]}. \
The \"calls\" array must stay empty: you have no tools. This paragraph is identical on every turn on purpose.";

/// Runs one real turn and returns its latency and the checked usage, or a fixed failure code.
fn one_turn(turn: usize, key: &str, url: &str) -> (u64, Result<Usage, (&'static str, String)>) {
    let prompt = format!("{PREFIX}\nUser: turno {turn}, ¿cómo va todo?");
    let mut body = super::request_body(&prompt);
    body["max_tokens"] = json!(MAX_TOKENS_LIVE);
    assert!(body["max_tokens"].as_u64().is_some_and(|n| n <= MAX_TOKENS_LIVE), "max_tokens must stay <= 200");
    assert!(body.get("tools").is_none(), "the request must not carry tools");
    assert_eq!(body["thinking"], json!({"type": "disabled"}));
    let started = Instant::now();
    let sent = super::post(url, key, &body.to_string(), Duration::from_secs(30), 64 * 1024);
    let ms = started.elapsed().as_millis() as u64;
    let text = match sent {
        Ok(t) => t,
        Err(e) => return (ms, Err((e.code, e.message))),
    };
    let raw: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let reasoning = raw["choices"][0]["message"]["reasoning_content"].as_str().unwrap_or("");
    if !reasoning.trim().is_empty() { return (ms, Err(("reasoning", "la respuesta trae razonamiento".into()))); }
    let Ok((content, usage)) = super::parse_answer(&text) else { return (ms, Err(("invalid", "la respuesta no se pudo usar".into()))) };
    let said = serde_json::from_str::<Value>(&content).ok().and_then(|v| v["say"].as_str().map(|s| !s.trim().is_empty()));
    let reply = crate::aether::protocol::parse_reply(&content);
    if said != Some(true) || reply.say.trim().is_empty() { return (ms, Err(("no_say", "la respuesta no trae un say".into()))); }
    (ms, Ok(usage))
}

#[test]
#[ignore]
fn live_deepseek_smoke() {
    use crate::deepseek_balance::{allowed, OsKeyStore, Service, BASE};
    if std::env::var("AETHER_LIVE_DEEPSEEK").as_deref() != Ok("1") {
        println!("live_deepseek_smoke skipped: AETHER_LIVE_DEEPSEEK!=1");
        return;
    }
    let Some(key) = Service::new(Box::new(OsKeyStore::deepseek()), BASE).stored_key() else {
        println!("no key stored");
        panic!("live smoke needs a stored DeepSeek key");
    };
    assert!(allowed(BASE), "the DeepSeek base is not allowed");
    let url = format!("{}/chat/completions", BASE.trim_end_matches('/'));

    let (mut sent, mut failed) = (0usize, 0usize);
    let (mut latencies, mut total) = (Vec::new(), Usage::default());
    for turn in 1..=MAX_TURNS {
        sent += 1;
        let (ms, result) = one_turn(turn, &key, &url);
        let (outcome, usage) = match result {
            Ok(u) => (Outcome::Ok, u),
            Err((code, message)) => {
                println!("turn {turn} failed: {code}: {message}");
                (Outcome::Err(code), Usage::default())
            }
        };
        println!("{}", report_line(turn, ms, outcome, usage));
        if outcome == Outcome::Ok {
            latencies.push(ms);
            total = Usage { cache_hit: total.cache_hit + usage.cache_hit, cache_miss: total.cache_miss + usage.cache_miss, output: total.output + usage.output };
        } else {
            failed += 1;
        }
    }
    assert_eq!(sent, MAX_TURNS, "exactly {MAX_TURNS} requests, never more");

    latencies.sort_unstable();
    let (p50, p95) = (percentile(&latencies, 50.0), percentile(&latencies, 95.0));
    println!("p50 {p50} ms | p95 {p95} ms");
    println!("tokens: hit {} miss {} out {}", total.cache_hit, total.cache_miss, total.output);
    println!("success {}/{MAX_TURNS}", latencies.len());
    println!("E-13 verdict: {}", if latencies.is_empty() { "sin-datos" } else { verdict(p50, p95) });
    assert_eq!(failed, 0, "{failed} of {MAX_TURNS} turns failed");
}
