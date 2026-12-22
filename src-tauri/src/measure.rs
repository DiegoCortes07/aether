//! What one model response measures: how big and how structured its answer is, and what each model call behind it used.
//!
//! The adapters attach it to the events they already emit (`AgentEvent::measured`), read from the program's own record.
//! It lives only in the process that reads that record: it never travels to a mirror, never reaches the usage ledger or
//! the budgets, and holds counts only, never the words of a prompt or an answer.
use crate::assistant::usage::Usage;
use serde_json::Value;

/// How much an answer says and how it is laid out. Counts of the text, not a judgement of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnswerShape {
    pub chars: u64,
    pub words: u64,
    pub headings: u64,
    pub list_items: u64,
    pub code_blocks: u64,
    pub tables: u64,
}

impl AnswerShape {
    /// Markup is not a word (`#`, `-`, the bars of a table). Lines inside a fenced block are code: their words count, and
    /// they are never headings, items or tables.
    pub fn of(text: &str) -> Self {
        let mut shape = Self { chars: text.chars().count() as u64, words: text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count() as u64, ..Self::default() };
        let mut fence: Option<(u8, usize)> = None;
        for line in text.lines().map(str::trim) {
            let first = line.bytes().next().unwrap_or(b' ');
            let run = line.bytes().take_while(|b| *b == first).count();
            if matches!(first, b'`' | b'~') && run >= 3 {
                match fence {
                    None => { shape.code_blocks += 1; fence = Some((first, run)); }
                    Some((open, width)) if open == first && run >= width && line.len() == run => fence = None,
                    Some(_) => {}
                }
                continue;
            }
            if fence.is_some() { continue; }
            if first == b'#' && run <= 6 && line[run..].starts_with(' ') { shape.headings += 1; }
            else if is_item(line) { shape.list_items += 1; }
            else if is_table_rule(line) { shape.tables += 1; }
        }
        shape
    }

    /// Headings, list items, code blocks and tables together: how much structure the answer has.
    pub fn elements(&self) -> u64 { self.headings + self.list_items + self.code_blocks + self.tables }
}

fn is_item(line: &str) -> bool {
    if ["- ", "* ", "+ ", "• "].iter().any(|mark| line.starts_with(mark)) { return true; }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    (1..=3).contains(&digits) && [". ", ") "].iter().any(|mark| line[digits..].starts_with(mark))
}

/// The `|---|:--:|` row every Markdown table has exactly once.
fn is_table_rule(line: &str) -> bool {
    line.contains('|') && line.contains("--") && line.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' '))
}

/// One call to a model as the program that made it recorded it. `usage.input` is the whole prompt, cached or not, for
/// every program: each parser adds up what its format reports apart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallUsage {
    /// What identifies the call in the program's record: the same key read again is the same call, never a second one.
    pub key: String,
    /// When the program says it answered, epoch milliseconds; `None` when it does not.
    pub ts: Option<u64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub usage: Usage,
    /// The part of `usage.cache_write` kept for an hour, which Anthropic lists at a higher price.
    pub cache_write_1h: Option<u64>,
    /// What the program itself says the call cost, in US dollars.
    pub cost_usd: Option<f64>,
}

/// What an adapter read next to an event.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measured {
    /// When this really happened, where the event's own time says something else: OpenCode and Antigravity stamp an answer
    /// with the moment they ASKED for it, and a Claude Code event has the time its line was read.
    pub at: Option<u64>,
    pub calls: Vec<CallUsage>,
    pub answer: Option<AnswerShape>,
    /// On a `TurnEnd`, when the program writes down the beginning of its turns: how long until its first block, and until
    /// the end.
    pub first_ms: Option<u64>,
    pub total_ms: Option<u64>,
    /// On a `Prompt`: the turn it landed in goes on. It is the program's own summary of a compacted conversation, or a
    /// message sent while the agent worked.
    pub continues: bool,
    /// The program wrote here that its model could not answer; the text is its own notice, not an answer.
    pub failed: bool,
}

impl Measured {
    pub fn answer(text: &str) -> Option<Box<Self>> { Some(Box::new(Self { answer: Some(AnswerShape::of(text)), ..Self::default() })) }
    pub fn seen_at(at: u64) -> Option<Box<Self>> { Some(Box::new(Self { at: Some(at), ..Self::default() })) }
    pub fn call(call: Option<CallUsage>) -> Option<Box<Self>> { call.map(|c| Box::new(Self { calls: vec![c], ..Self::default() })) }
}

fn count(v: &Value, pointer: &str) -> Option<u64> { v.pointer(pointer).and_then(Value::as_u64) }
fn text(v: &Value, pointer: &str) -> Option<String> { v.pointer(pointer).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned) }

/// A positive price. A program that prices nothing writes 0, which is not a free call.
fn price(v: Option<&Value>) -> Option<f64> { v.and_then(Value::as_f64).filter(|c| c.is_finite() && *c > 0.0) }

/// Whether a model answered at all: a failed request is written down with every count at 0.
fn used(usage: &Usage) -> bool { [usage.input, usage.output, usage.cache_read, usage.cache_write].iter().flatten().any(|n| *n > 0) }

/// The whole prompt of a format that reports the part it did not read from the cache apart. Without that part the size of
/// the prompt is unknown.
fn whole(uncached: Option<u64>, read: Option<u64>, write: Option<u64>) -> Option<u64> {
    uncached.map(|n| n.saturating_add(read.unwrap_or(0)).saturating_add(write.unwrap_or(0)))
}

/// An `assistant` line of a Claude Code transcript. One message is written as several lines, one per content block, each with
/// the usage of the whole message: `message.id` tells them apart from another call.
pub fn claude_call(line: &Value) -> Option<CallUsage> {
    if line.get("type").and_then(Value::as_str) != Some("assistant") { return None; }
    let n = |field: &str| count(line, &format!("/message/usage/{field}"));
    let (read, write) = (n("cache_read_input_tokens"), n("cache_creation_input_tokens"));
    let usage = Usage { input: whole(n("input_tokens"), read, write), output: n("output_tokens"), cache_read: read, cache_write: write, ..Usage::default() };
    // `<synthetic>` is a line Claude Code writes itself (an error, a limit): no model answered.
    let model = text(line, "/message/model").filter(|m| !m.starts_with('<'))?;
    used(&usage).then(|| CallUsage {
        key: text(line, "/message/id").or_else(|| text(line, "/uuid")).unwrap_or_default(),
        ts: line.get("timestamp").and_then(Value::as_str).and_then(crate::timeutil::parse_iso_ms),
        provider: Some("anthropic".into()), model: Some(model), usage,
        cache_write_1h: n("cache_creation/ephemeral_1h_input_tokens"), cost_usd: None,
    })
}

/// The `token_count` record of a Codex rollout. `last_total` is the running total of the last one read: Codex writes the
/// record again, with the same totals, when only a rate limit changed.
pub fn codex_call(payload: &Value, ts: u64, model: Option<&str>, last_total: &mut Option<u64>) -> Option<CallUsage> {
    if payload.get("type").and_then(Value::as_str) != Some("token_count") { return None; }
    let total = count(payload, "/info/total_token_usage/total_tokens")?;
    if last_total.replace(total) == Some(total) { return None; }
    let n = |field: &str| count(payload, &format!("/info/last_token_usage/{field}"));
    let usage = Usage { input: n("input_tokens"), output: n("output_tokens"), cache_read: n("cached_input_tokens"),
        cache_write: n("cache_write_input_tokens"), ..Usage::default() };
    used(&usage).then(|| CallUsage { key: format!("{total}"), ts: Some(ts), provider: Some("openai".into()),
        model: model.map(str::to_owned), usage, ..CallUsage::default() })
}

/// An assistant message of a Gentle Shell session.
pub fn gentle_call(line: &Value, ts: u64) -> Option<CallUsage> {
    let n = |field: &str| count(line, &format!("/message/usage/{field}"));
    let (read, write) = (n("cacheRead"), n("cacheWrite"));
    let usage = Usage { input: whole(n("input"), read, write), output: n("output"), cache_read: read, cache_write: write, ..Usage::default() };
    let cost = line.pointer("/message/usage/cost");
    used(&usage).then(|| CallUsage {
        key: text(line, "/id").unwrap_or_else(|| ts.to_string()), ts: Some(ts),
        provider: text(line, "/message/provider"), model: text(line, "/message/model"), usage, cache_write_1h: None,
        cost_usd: price(cost.and_then(|c| c.get("total")).or(cost)),
    })
}

/// A finished assistant message of OpenCode.
pub fn opencode_call(message: &Value, key: &str, ts: u64) -> Option<CallUsage> {
    let n = |field: &str| count(message, &format!("/tokens/{field}"));
    let (read, write) = (n("cache/read"), n("cache/write"));
    let usage = Usage { input: whole(n("input"), read, write), output: n("output"), cache_read: read, cache_write: write, ..Usage::default() };
    used(&usage).then(|| CallUsage {
        key: key.to_owned(), ts: Some(ts), provider: text(message, "/model/providerID"), model: text(message, "/model/id"), usage,
        cache_write_1h: None, cost_usd: price(message.get("cost")),
    })
}

/// A model response of an Antigravity transcript. The model is the one of the session, which the event carries.
pub fn agy_call(record: &Value, key: &str, ts: u64) -> Option<CallUsage> {
    let read = count(record, "/cache_read_tokens");
    let usage = Usage { input: whole(count(record, "/input_tokens"), read, None), output: count(record, "/output_tokens"), cache_read: read, ..Usage::default() };
    used(&usage).then(|| CallUsage { key: key.to_owned(), ts: Some(ts), provider: Some("google".into()), usage, ..CallUsage::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn counts(c: &CallUsage) -> [Option<u64>; 4] { [c.usage.input, c.usage.output, c.usage.cache_read, c.usage.cache_write] }

    #[test]
    fn an_answer_is_measured_by_its_size_and_its_layout() {
        let text = "# Título\n\nHola, señor.\n- uno\n* dos\n1. tres\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n\n```rust\n# no es un título\n- ni un punto\n```\n";
        let shape = AnswerShape::of(text);
        assert_eq!((shape.headings, shape.list_items, shape.tables, shape.code_blocks), (1, 3, 1, 1));
        assert_eq!((shape.chars, shape.elements()), (text.chars().count() as u64, 6));
        assert_eq!(AnswerShape::of("# Dos\n- palabras").words, 2, "marks are not words");
        assert_eq!(AnswerShape::of(""), AnswerShape::default());
    }

    #[test]
    fn prose_that_only_looks_like_markdown_is_not_structure() {
        for text in ["#etiqueta", "-5 grados", "2026. Un año", "a -- b", "**negrita**", "---", "3.14 es pi"] {
            assert_eq!(AnswerShape::of(text).elements(), 0, "{text}");
        }
        // A longer fence holds a shorter one, and an unclosed block runs to the end.
        assert_eq!(AnswerShape::of("````md\n```\n# x\n```\n````\n# y").headings, 1);
        assert_eq!(AnswerShape::of("```\n# x\n- y").elements(), 1);
    }

    #[test]
    fn a_claude_line_gives_the_whole_prompt_and_the_identity_of_its_message() {
        let line = json!({"type":"assistant","timestamp":"2026-11-02T03:00:00.000Z","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{
            "input_tokens":2,"cache_creation_input_tokens":500,"cache_read_input_tokens":1000,"output_tokens":30,
            "cache_creation":{"ephemeral_1h_input_tokens":500,"ephemeral_5m_input_tokens":0}}}});
        let call = claude_call(&line).unwrap();
        assert_eq!(counts(&call), [Some(1502), Some(30), Some(1000), Some(500)]);
        assert_eq!((call.key.as_str(), call.cache_write_1h, call.ts), ("msg_1", Some(500), Some(1_793_588_400_000)));
        assert_eq!((call.provider.as_deref(), call.model.as_deref()), (Some("anthropic"), Some("claude-opus-5-5")));
        for other in [json!({"type":"user","message":{"usage":{"input_tokens":1}}}), json!({"type":"assistant","message":{"model":"m"}}),
            json!({"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0,"output_tokens":0}}})] {
            assert_eq!(claude_call(&other), None, "{other}");
        }
    }

    #[test]
    fn a_codex_count_is_one_call_until_its_running_total_moves() {
        let record = |total: u64, input: u64| json!({"type":"token_count","info":{"total_token_usage":{"total_tokens":total},
            "last_token_usage":{"input_tokens":input,"cached_input_tokens":40,"cache_write_input_tokens":0,"output_tokens":7}}});
        let mut last = None;
        let call = codex_call(&record(107, 100), 5, Some("gpt-6.2-sol"), &mut last).unwrap();
        assert_eq!(counts(&call), [Some(100), Some(7), Some(40), Some(0)], "Codex already reports the whole prompt");
        assert_eq!((call.model.as_deref(), call.ts), (Some("gpt-6.2-sol"), Some(5)));
        assert_eq!(codex_call(&record(107, 100), 6, None, &mut last), None, "the same totals again are a rate-limit update");
        assert!(codex_call(&record(300, 186), 7, None, &mut last).is_some());
        assert_eq!(codex_call(&json!({"type":"token_count","info":null}), 8, None, &mut last), None);
    }

    #[test]
    fn gentle_shell_opencode_and_antigravity_report_the_cache_apart_from_the_input() {
        let gentle = json!({"id":"e1","message":{"provider":"anthropic","model":"claude-sonnet-5-5","usage":{"input":3,"output":20,"cacheRead":900,"cacheWrite":97,"cost":{"total":0.5}}}});
        let call = gentle_call(&gentle, 9).unwrap();
        assert_eq!((counts(&call), call.cost_usd, call.key.as_str()), ([Some(1000), Some(20), Some(900), Some(97)], Some(0.5), "e1"));
        let open = json!({"model":{"id":"glm-5.4","providerID":"opencode-go"},"cost":0,"tokens":{"input":10,"output":2,"cache":{"read":90,"write":0}}});
        let call = opencode_call(&open, "k", 9).unwrap();
        assert_eq!((counts(&call), call.cost_usd), ([Some(100), Some(2), Some(90), Some(0)], None), "a price of 0 is no price");
        let agy = agy_call(&json!({"input_tokens":10,"output_tokens":2,"cache_read_tokens":90}), "k", 9).unwrap();
        assert_eq!(counts(&agy), [Some(100), Some(2), Some(90), None]);
    }

    #[test]
    fn what_a_program_does_not_report_stays_unknown() {
        let only_output = gentle_call(&json!({"message":{"usage":{"output":4,"cacheRead":9}}}), 1).unwrap();
        assert_eq!(counts(&only_output), [None, Some(4), Some(9), None], "the uncached part is missing: so is the size of the prompt");
        assert_eq!(gentle_call(&json!({"message":{}}), 1), None);
        assert_eq!(gentle_call(&json!({"message":{"usage":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}}}), 1), None, "a request that failed");
        assert_eq!(opencode_call(&json!({"tokens":{}}), "k", 1), None);
        assert_eq!(agy_call(&json!({}), "k", 1), None);
    }
}
