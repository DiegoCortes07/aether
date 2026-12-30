//! `chat_history`: the chat AETHER is in, and what its engine failed at, read back by the model (read-only).
//!
//! Before it, the model only had the last turns of its own prompt: an older page, or the error a failed turn showed the user,
//! was nowhere it could look. The chat is always the one this turn runs in (no argument names another). What an API engine was
//! told lives in memory only, so it is counted here and never shown: this result also reaches engines whose chat is saved.
use super::{block, Aether, AetherEvent, AssistantError, Call, ToolOutcome};
use super::investigation_intent::fold;
use crate::persistence::{engine_failures::EngineFailure, AetherTurn};
use serde_json::{json, Value};

pub(super) const TOOL: &str = "chat_history";
const PAGE: usize = 30;
const FAILURES: usize = 10;
/// What a page shows of each turn; `{"id":N}` reads one whole.
const TURN_CHARS: usize = 600;
/// Limit both work and returned text. A page may have no hits but still have a cursor.
const SEARCH_TURNS: usize = 4 * PAGE;
const SEARCH_HITS: usize = 6;
const QUERY_CHARS: usize = 120;

enum Ask<'a> { Page { before: i64, query: Option<&'a str> }, Turn { id: i64, offset: usize } }

/// Keep accepting the older catalogue's zero placeholders for numeric arguments.
fn parse(args: &Value) -> Option<Ask<'_>> {
    if args.is_null() { return Some(Ask::Page { before: i64::MAX, query: None }); }
    let args = args.as_object()?;
    if args.keys().any(|k| !matches!(k.as_str(), "before" | "id" | "offset" | "query")) { return None; }
    let number = |key: &str| match args.get(key) { None | Some(Value::Null) => Some(0), Some(v) => v.as_i64().filter(|n| *n >= 0) };
    let (before, id, offset) = (number("before")?, number("id")?, usize::try_from(number("offset")?).ok()?);
    let query = match args.get("query") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let text = value.as_str()?.trim();
            if id != 0 || offset != 0 || text.is_empty() || text.chars().nth(QUERY_CHARS).is_some() { return None; }
            Some(text)
        }
    };
    if id > 0 { return Some(Ask::Turn { id, offset }); }
    Some(Ask::Page { before: if before > 0 { before } else { i64::MAX }, query })
}

fn fits(value: &Value, budget: usize) -> Option<String> {
    Some(value.to_string()).filter(|text| block(text, "tool_results").len() <= budget)
}

/// Map folded character positions (`start_pos`, inclusive `last_pos`) back to
/// original character indices in `text`. Lowercasing a single character can
/// expand it (e.g. `İ`).
fn folded_char_span(text: &str, start_pos: usize, last_pos: usize) -> Option<(usize, usize)> {
    let mut folded_idx = 0usize;
    let mut start_orig = None;
    for (orig_idx, ch) in text.chars().enumerate() {
        for _ in ch.to_lowercase() {
            if folded_idx == start_pos {
                start_orig = Some(orig_idx);
            }
            if folded_idx == last_pos {
                return Some((start_orig?, orig_idx + 1));
            }
            folded_idx += 1;
        }
    }
    None
}

/// Match `needle` (already folded) against `text`, returning `(match_offset, span_width)`
/// in original characters. Tries an exact contiguous folded substring first; otherwise,
/// when the query has >= 2 distinct whitespace-separated terms and all appear in `text`,
/// returns the tightest window covering every term.
fn match_span(text: &str, needle: &str) -> Option<(usize, usize)> {
    let folded = fold(text);
    if let Some(byte_start) = folded.find(needle) {
        let start_pos = folded[..byte_start].chars().count();
        let (at, _) = folded_char_span(text, start_pos, start_pos)?;
        return Some((at, needle.chars().count()));
    }
    let mut terms: Vec<&str> = Vec::new();
    for term in needle.split_whitespace() {
        if !term.is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
    }
    if terms.len() < 2 || terms.iter().any(|term| !folded.contains(term)) {
        return None;
    }
    let mut events: Vec<(usize, usize, usize)> = Vec::new();
    for (tid, term) in terms.iter().enumerate() {
        for (byte_start, matched) in folded.match_indices(term) {
            events.push((byte_start, byte_start + matched.len(), tid));
        }
    }
    events.sort_unstable_by_key(|&(start, end, tid)| (start, end, tid));

    let k = terms.len();
    let mut counts = vec![0usize; k];
    let mut latest_end = vec![0usize; k];
    let mut covered = 0usize;
    let mut left = 0usize;
    let mut best: Option<(usize, usize)> = None;

    for &(_, end, tid) in &events {
        if counts[tid] == 0 {
            covered += 1;
        }
        counts[tid] += 1;
        latest_end[tid] = end;
        if covered == k {
            while counts[events[left].2] > 1 {
                counts[events[left].2] -= 1;
                left += 1;
            }
            let win_start = events[left].0;
            let win_end = latest_end.iter().copied().max().unwrap_or(end);
            let span = win_end.saturating_sub(win_start);
            if best.is_none_or(|(b_start, b_end)| span < b_end.saturating_sub(b_start)) {
                best = Some((win_start, win_end));
            }
        }
    }

    let (best_start, best_end) = best?;
    let start_pos = folded[..best_start].chars().count();
    let end_pos = folded[..best_end].chars().count();
    let last_pos = end_pos.saturating_sub(1).max(start_pos);
    let (at, end_orig) = folded_char_span(text, start_pos, last_pos)?;
    Some((at, end_orig.saturating_sub(at).max(1)))
}

/// Search the same projected rows as ordinary history, newest first. Keep
/// page order chronological. Never step over a hit dropped to fit the budget.
fn search(rows: &[AetherTurn], query: &str, now: u64, notice: Option<&str>, budget: usize) -> Option<String> {
    let needle = fold(query);
    let width = needle.chars().count();
    let mut hits = Vec::new();
    let mut scanned = 0;
    for turn in rows.iter().rev().take(SEARCH_TURNS) {
        scanned += 1;
        if let Some((at, span)) = match_span(&turn.text, &needle) {
            hits.push((turn, at, span, scanned));
            if hits.len() == SEARCH_HITS { break; }
        }
    }

    let mut radius = 96;
    let mut max_span = 320usize;
    loop {
        let turns: Vec<_> = hits.iter().rev().map(|&(turn, at, span, _)| {
            let start = at.saturating_sub(radius);
            let mut chars = turn.text.chars().skip(start);
            let text: String = chars.by_ref().take(at - start + span.min(max_span) + radius).collect();
            json!({"id": turn.id, "role": turn.role, "agoSecs": now.saturating_sub(turn.ts) / 1000,
                "text": text, "matchOffset": at, "cut": start > 0 || chars.next().is_some()})
        }).collect();
        let next = (scanned < rows.len()).then(|| rows[rows.len() - scanned].id);
        // Ending the scan does not make an excerpt a complete message, or
        // restore private in-memory turns. Only nextBefore indicates more rows.
        let partial = next.is_some() || notice.is_some() || turns.iter().any(|row| row["cut"] == true);
        let mut page = json!({"state": if partial { "partial" } else { "ok" }, "untrusted": true,
            "turns": turns, "scanned": scanned, "nextBefore": next});
        if let Some(text) = notice { page["notSaved"] = json!(text); }
        if let Some(text) = fits(&page, budget) { return Some(text); }
        if hits.len() > 1 {
            hits.pop();
            scanned = hits.last()?.3;
        } else if !hits.is_empty() && radius > 0 {
            radius /= 2;
        } else if !hits.is_empty() && max_span > width && hits[0].2 > width {
            max_span = (max_span.min(hits[0].2) / 2).max(width);
        } else {
            return None;
        }
    }
}

impl Aether {
    /// Keeps the failure of the engine that was answering. Best effort: the user already sees the error itself.
    pub(super) fn record_engine_failure(&self, engine: &str, model: &str, error: &AssistantError) {
        if error.code == "cancelled" { return; }
        let Some(memory) = self.assistant.memory() else { return };
        let _ = memory.record_engine_failure(&EngineFailure {
            ts: crate::collector::now_ms(), conversation: self.conversation_key().unwrap_or_default(),
            user_turn: *self.current_turn_id.lock().unwrap(), engine: engine.into(), model: model.into(),
            code: error.code.into(), message: error.message.clone(),
        });
    }

    pub(super) fn chat_history(&self, call: &Call, budget: usize) -> ToolOutcome {
        let result = parse(&call.args).ok_or_else(|| "refused: usa before y query opcional (1–120 caracteres), o id y offset enteros; solo el chat actual".to_owned())
            .and_then(|ask| self.read_chat(ask, budget));
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: result.is_ok(), summary: "historial de este chat".into() });
        ToolOutcome::Result(result.unwrap_or_else(|why| why))
    }

    fn read_chat(&self, ask: Ask<'_>, budget: usize) -> Result<String, String> {
        let unavailable = || json!({"state": "unavailable", "reason": "no pude leer el historial guardado"}).to_string();
        let memory = self.assistant.memory().ok_or_else(unavailable)?;
        let key = self.conversation_key();
        if key.as_deref().is_some_and(|c| memory.purposes_excluded(c)) {
            return Err("refused: el usuario excluyó este chat del contexto futuro".into());
        }
        let now = crate::collector::now_ms();
        let ago = |ts: u64| now.saturating_sub(ts) / 1000;
        let page = |before: i64, n: usize| -> Result<Vec<AetherTurn>, String> {
            match &key {
                Some(chat) => memory.context_page(chat, before, n),
                None => memory.legacy_context_page(before, n),
            }.map_err(|_| unavailable())
        };
        match ask {
            Ask::Turn { id, offset } => {
                let turn = page(id.saturating_add(1), 1)?.pop().filter(|t| t.id == id).ok_or("refused: ese turno no es de este chat")?;
                let mut take = budget;
                loop {
                    let text: String = turn.text.chars().skip(offset).take(take).collect();
                    let shown = text.chars().count();
                    if shown == 0 && offset > 0 { return Err("refused: ese turno no llega a ese offset".into()); }
                    let more = turn.text.chars().nth(offset + shown).is_some();
                    let value = json!({"state": if more { "partial" } else { "ok" }, "untrusted": true, "id": turn.id, "agoSecs": ago(turn.ts),
                        "role": turn.role, "text": text, "nextOffset": more.then_some(offset + shown)});
                    if let Some(text) = fits(&value, budget) { return Ok(text); }
                    if take <= 1 { return Err(unavailable()); }
                    take /= 2;
                }
            }
            Ask::Page { before, query } => {
                let first = before == i64::MAX;
                let private = if first { self.thread.turns(key.as_ref()).len() } else { 0 };
                let notice = (private > 0).then(|| format!("{private} mensajes con motores por API solo están en memoria: no se guardan ni se muestran aquí"));
                if let Some(query) = query {
                    // When the question has a saved id, don't use it as
                    // evidence for its own answer.
                    let prior = match key.as_ref() {
                        Some(_) => *self.current_turn_id.lock().unwrap(),
                        None => self.thread.portable.desktop_question(),
                    }.unwrap_or(i64::MAX);
                    let rows = page(before.min(prior), SEARCH_TURNS + 1)?;
                    return search(&rows, query, now, notice.as_deref(), budget).ok_or_else(unavailable);
                }
                let mut rows = page(before, PAGE + 1)?;
                let mut older = rows.len() > PAGE;
                if older { rows.remove(0); }
                let mut failures = if first { memory.engine_failures(FAILURES).map_err(|_| unavailable())? } else { Vec::new() };
                let here = key.clone().unwrap_or_default();
                loop {
                    let turns: Vec<Value> = rows.iter().map(|t| {
                        let mut row = json!({"id": t.id, "agoSecs": ago(t.ts), "role": t.role, "text": t.text.chars().take(TURN_CHARS).collect::<String>()});
                        if t.text.chars().nth(TURN_CHARS).is_some() { row["cut"] = json!(true); }
                        row
                    }).collect();
                    let mut value = json!({"state": "ok", "untrusted": true, "turns": turns, "nextBefore": rows.first().filter(|_| older).map(|t| t.id)});
                    if first {
                        value["engineFailures"] = failures.iter().map(|f| json!({"agoSecs": ago(f.ts), "engine": f.engine, "model": f.model, "code": f.code,
                            "message": f.message, "turn": f.user_turn, "thisChat": f.conversation == here})).collect();
                    }
                    if let Some(text) = &notice { value["notSaved"] = json!(text); }
                    if let Some(text) = fits(&value, budget) { return Ok(text); }
                    // The newest turns and failures stay: what is dropped is the oldest, and `nextBefore` reaches it.
                    if rows.len() > 1 { rows.remove(0); older = true; }
                    else if failures.pop().is_none() { return Err(unavailable()); }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{Assistant, Limits, Provider, ProviderReply};
    use crate::persistence::Memory;
    use std::sync::{atomic::AtomicBool, Arc};

    struct Quiet;
    impl Provider for Quiet {
        fn name(&self) -> &'static str { "quiet" }
        fn model(&self) -> String { "quiet".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            Err(AssistantError::new("provider", "offline"))
        }
    }

    fn test_app() -> (Arc<Aether>, Arc<Memory>) {
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        let assistant = Arc::new(Assistant::new(
            Arc::new(crate::store::EventStore::new(16)),
            Arc::new(Quiet),
            None,
            Limits::default(),
        ));
        assistant.set_memory(memory.clone());
        let app = Aether::new(assistant, Arc::new(crate::monitor::Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
        app.bind_conversation("tui");
        (app, memory)
    }

    fn call_history(app: &Aether, args: Value, budget: usize) -> Value {
        let ToolOutcome::Result(raw) = app.chat_history(&Call { tool: TOOL.into(), args }, budget) else {
            panic!("chat_history must return ToolOutcome::Result");
        };
        serde_json::from_str(&raw).unwrap_or_else(|e| panic!("invalid JSON ({e}): {raw}"))
    }

    #[test]
    fn multi_word_query_matches_non_contiguous_terms_with_accurate_match_offset_and_excerpt() {
        let (app, memory) = test_app();
        let prefix = "İ 🐚 ".repeat(40);
        let tail = "Referencia de la linterna: REF-12345.";
        let id = memory.insert_chat_turn("tui", "user", &format!("{prefix}{tail}"), 1).unwrap();

        for query in ["referencia linterna", "linterna referencia", "referencía linterna", "  referencia   linterna  "] {
            let page = call_history(&app, json!({"query": query}), 4_000);
            assert_eq!(page["turns"].as_array().unwrap().len(), 1, "query={query} page={page}");
            let hit = &page["turns"][0];
            assert_eq!(hit["id"], id);
            assert_eq!(hit["matchOffset"], prefix.chars().count(), "query={query} hit={hit}");
            assert!(hit["text"].as_str().unwrap().contains("REF-12345"), "query={query} hit={hit}");
            let opened = call_history(&app, json!({"id": id, "offset": hit["matchOffset"]}), 4_000);
            assert_eq!(opened["text"], tail, "opening at matchOffset must start cleanly at the match");
        }

        // Exact contiguous match remains identical.
        let exact = call_history(&app, json!({"query": "Referencia de la linterna"}), 4_000);
        assert_eq!(exact["turns"][0]["matchOffset"], prefix.chars().count());
        assert!(exact["turns"][0]["text"].as_str().unwrap().contains("REF-12345"));

        // Every term must be present.
        let absent = call_history(&app, json!({"query": "referencia sonda"}), 4_000);
        assert_eq!(absent["turns"], json!([]));
        assert_eq!(absent["state"], "ok");
    }

    #[test]
    fn multi_word_query_prefers_tightest_window_over_distant_earlier_term() {
        let (app, memory) = test_app();
        let lead = format!("Primera referencia suelta. {}", "relleno ".repeat(40));
        let target = "Referencia de la linterna: REF-TIGHT.";
        let id = memory.insert_chat_turn("tui", "aether", &format!("{lead}{target}"), 1).unwrap();

        let page = call_history(&app, json!({"query": "referencia linterna"}), 4_000);
        assert_eq!(page["turns"].as_array().unwrap().len(), 1, "{page}");
        let hit = &page["turns"][0];
        assert_eq!(hit["id"], id);
        assert_eq!(hit["matchOffset"], lead.chars().count(), "must anchor at tightest span, not distant first term: {hit}");
        assert!(hit["text"].as_str().unwrap().contains("REF-TIGHT"), "{hit}");
    }

    #[test]
    fn multi_word_query_preserves_pagination_and_current_turn_clamp_and_small_budgets() {
        let (app, memory) = test_app();
        let target_id = memory.insert_chat_turn("tui", "user", "Referencia de la linterna: REF-OLD", 1).unwrap();
        for n in 0..130 {
            memory.conversation_add_turn("tui", "aether", &format!("Apunte {n}."), 2 + n).unwrap();
        }
        let current = memory.insert_chat_turn("tui", "user", "¿Qué referencia de la linterna acordamos?", 200).unwrap();
        *app.current_turn_id.lock().unwrap() = Some(current);

        // First page: empty hits (current turn clamped out), partial with nextBefore cursor.
        let first = call_history(&app, json!({"query": "referencia linterna"}), 4_000);
        assert_eq!(first["state"], "partial", "{first}");
        assert_eq!(first["turns"], json!([]), "current turn must stay clamped out: {first}");
        let next = first["nextBefore"].as_i64().expect("nextBefore must be set for empty scanned page");

        // Second page: finds older turn and completes scan.
        let second = call_history(&app, json!({"query": "referencia linterna", "before": next}), 4_000);
        assert_eq!(second["turns"].as_array().unwrap().len(), 1, "{second}");
        assert_eq!(second["turns"][0]["id"], target_id);
        assert!(second["turns"][0]["text"].as_str().unwrap().contains("REF-OLD"));
        assert!(second["nextBefore"].is_null());

        // Absent multi-word query still paginates cleanly with nextBefore until exhausted.
        let miss1 = call_history(&app, json!({"query": "referencia sonda"}), 4_000);
        assert_eq!(miss1["state"], "partial");
        assert_eq!(miss1["turns"], json!([]));
        let miss2 = call_history(&app, json!({"query": "referencia sonda", "before": miss1["nextBefore"]}), 4_000);
        assert_eq!(miss2["state"], "ok");
        assert_eq!(miss2["turns"], json!([]));
        assert!(miss2["nextBefore"].is_null());

        // Far-apart terms under a tight budget still succeed instead of returning unavailable.
        let wide_id = memory.insert_chat_turn("tui", "aether", &format!("Alfa {} Beta", "z".repeat(1500)), 250).unwrap();
        *app.current_turn_id.lock().unwrap() = None;
        let tight = call_history(&app, json!({"query": "alfa beta"}), 950);
        assert_eq!(tight["turns"].as_array().unwrap().len(), 1, "{tight}");
        assert_eq!(tight["turns"][0]["id"], wide_id);
        assert_eq!(tight["turns"][0]["matchOffset"], 0);
    }
}
