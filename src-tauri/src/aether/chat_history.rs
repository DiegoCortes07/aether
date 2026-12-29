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

/// A byte index in the folded string is not a character offset in the saved
/// message. Even lowercasing a single character can expand it (e.g. İ).
fn match_offset(text: &str, needle: &str) -> Option<usize> {
    let folded = fold(text);
    let position = folded[..folded.find(needle)?].chars().count();
    text.chars().enumerate().flat_map(|(index, ch)| ch.to_lowercase().map(move |_| index)).nth(position)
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
        if let Some(at) = match_offset(&turn.text, &needle) {
            hits.push((turn, at, scanned));
            if hits.len() == SEARCH_HITS { break; }
        }
    }

    let mut radius = 96;
    loop {
        let turns: Vec<_> = hits.iter().rev().map(|&(turn, at, _)| {
            let start = at.saturating_sub(radius);
            let mut chars = turn.text.chars().skip(start);
            let text: String = chars.by_ref().take(at - start + width + radius).collect();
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
            scanned = hits.last()?.2;
        } else if !hits.is_empty() && radius > 0 {
            radius /= 2;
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
