//! `chat_history`: the chat AETHER is in, and what its engine failed at, read back by the model (read-only).
//!
//! Before it, the model only had the last turns of its own prompt: an older page, or the error a failed turn showed the user,
//! was nowhere it could look. The chat is always the one this turn runs in (no argument names another). What an API engine was
//! told lives in memory only, so it is counted here and never shown: this result also reaches engines whose chat is saved.
use super::{block, recent_turns, Aether, AetherEvent, AssistantError, Call, ToolOutcome};
use crate::persistence::{engine_failures::EngineFailure, AetherTurn};
use serde_json::{json, Value};

pub(super) const TOOL: &str = "chat_history";
const PAGE: usize = 30;
const FAILURES: usize = 10;
/// What a page shows of each turn; `{"id":N}` reads one whole.
const TURN_CHARS: usize = 600;
/// The legacy chat has no keyset query: this is all its table keeps.
const LEGACY_TURNS: usize = 500;

enum Ask { Page { before: i64 }, Turn { id: i64, offset: usize } }

/// `null` and 0 mean «not given», because the catalogue shows every argument with a 0.
fn parse(args: &Value) -> Option<Ask> {
    let empty = serde_json::Map::new();
    let args = match args { Value::Null => &empty, other => other.as_object()? };
    if args.keys().any(|k| !matches!(k.as_str(), "before" | "id" | "offset")) { return None; }
    let number = |key: &str| match args.get(key) { None | Some(Value::Null) => Some(0), Some(v) => v.as_i64().filter(|n| *n >= 0) };
    let (before, id, offset) = (number("before")?, number("id")?, usize::try_from(number("offset")?).ok()?);
    if id > 0 { return Some(Ask::Turn { id, offset }); }
    Some(Ask::Page { before: if before > 0 { before } else { i64::MAX } })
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
        let result = parse(&call.args).ok_or("refused: usa solo before, id y offset, enteros; el chat es siempre el actual".to_owned())
            .and_then(|ask| self.read_chat(ask, budget));
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: result.is_ok(), summary: "historial de este chat".into() });
        ToolOutcome::Result(result.unwrap_or_else(|why| why))
    }

    fn read_chat(&self, ask: Ask, budget: usize) -> Result<String, String> {
        let unavailable = || json!({"state": "unavailable", "reason": "no pude leer el historial guardado"}).to_string();
        let memory = self.assistant.memory().ok_or_else(unavailable)?;
        let key = self.conversation_key();
        if key.as_deref().is_some_and(|c| memory.purposes_excluded(c)) {
            return Err("refused: el usuario excluyó este chat del contexto futuro".into());
        }
        let now = crate::collector::now_ms();
        let ago = |ts: u64| now.saturating_sub(ts) / 1000;
        let page = |before: i64, n: usize| -> Result<Vec<AetherTurn>, String> {
            if let Some(chat) = &key { return memory.conversation_page(chat, before, n).map_err(|_| unavailable()); }
            let mut turns: Vec<_> = recent_turns(&memory, None, LEGACY_TURNS).into_iter().filter(|t| t.id < before).collect();
            turns.drain(..turns.len().saturating_sub(n));
            Ok(turns)
        };
        let fits = |v: &Value| Some(v.to_string()).filter(|text| block(text, "tool_results").len() <= budget);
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
                    if let Some(text) = fits(&value) { return Ok(text); }
                    if take <= 1 { return Err(unavailable()); }
                    take /= 2;
                }
            }
            Ask::Page { before } => {
                let mut rows = page(before, PAGE + 1)?;
                let mut older = rows.len() > PAGE;
                if older { rows.remove(0); }
                let first = before == i64::MAX;
                let mut failures = if first { memory.engine_failures(FAILURES).map_err(|_| unavailable())? } else { Vec::new() };
                let private = if first { self.thread.turns(key.as_ref()).len() } else { 0 };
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
                    if private > 0 {
                        value["notSaved"] = json!(format!("{private} mensajes con motores por API solo están en memoria: no se guardan ni se muestran aquí"));
                    }
                    if let Some(text) = fits(&value) { return Ok(text); }
                    // The newest turns and failures stay: what is dropped is the oldest, and `nextBefore` reaches it.
                    if rows.len() > 1 { rows.remove(0); older = true; }
                    else if failures.pop().is_none() { return Err(unavailable()); }
                }
            }
        }
    }
}
