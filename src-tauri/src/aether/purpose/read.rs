//! Read through the same scoped view as the human turn. The caller can page
//! through every visible item, but cannot change identity, project or state.
use super::{describe, fold, select, Aether, Memory, Purpose, Scope};
use crate::aether::{block, AetherEvent, Call, ToolOutcome};
use serde_json::{json, Value};

pub(in crate::aether) const TOOL: &str = "purpose_read";
const UNAVAILABLE: &str = "refused: no hay una memoria de propósitos disponible para este turno";
const INVALID: &str = "refused: usa view (pending/all/closed), query y before; o id y offset, sin cambiar el ámbito";
const SMALL: &str = "refused: no hay espacio para la página solicitada";

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Ask {
    view: Option<String>,
    query: Option<String>,
    before: i64,
    id: i64,
    offset: usize,
}

impl Ask {
    fn parse(value: &Value) -> Result<Self, &'static str> {
        let ask: Ask = if value.is_null() { Self::default() }
            else if value.is_object() { serde_json::from_value(value.clone()).map_err(|_| INVALID)? }
            else { return Err(INVALID); };
        if ask.before < 0 || ask.id < 0 || (ask.offset != 0 && ask.id == 0)
            || (ask.id != 0 && (ask.before != 0 || ask.query.as_deref().is_some_and(|q| !q.trim().is_empty())))
            || !matches!(ask.view.as_deref(), None | Some("all" | "pending" | "closed"))
            || ask.query.as_deref().is_some_and(|q| q.len() > 256 || q.chars().any(char::is_control))
        { return Err(INVALID); }
        Ok(ask)
    }

    fn includes(&self, item: &Purpose) -> bool {
        match self.view.as_deref() {
            Some("pending") if select::closed(item) || item.title.is_empty() => return false,
            Some("closed") if !select::closed(item) => return false,
            _ => {}
        }
        let Some(q) = self.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) else { return true };
        let keys = select::terms(q);
        let phrase = fold(q);
        let matches = |s: &str| fold(s).contains(&phrase) || !keys.is_disjoint(&select::terms(s));
        matches(&item.title) || item.parts.iter().any(|(key, part)| describe::part_label(key).is_some() && matches(&part.body))
    }
}

fn fits(value: Value, budget: usize) -> Option<String> {
    let text = value.to_string();
    (block(&text, "tool_results").len() <= budget).then_some(text)
}

fn detail(item: &Purpose, now: u64, offset: usize, budget: usize) -> Result<String, &'static str> {
    let full = describe::record(item, now);
    let total = full.chars().count();
    if offset >= total { return Err(INVALID); }
    let mut take = budget.min(total - offset);
    while take > 0 {
        let part: String = full.chars().skip(offset).take(take).collect();
        let end = offset + take;
        if let Some(page) = fits(json!({"untrusted":true, "id":item.id, "detail":part,
            "nextOffset":(end < total).then_some(end)}), budget) { return Ok(page); }
        take /= 2;
    }
    Err(SMALL)
}

fn read(db: &Memory, scope: &Scope, ask: &Ask, budget: usize, seen: &mut Vec<i64>) -> Result<String, &'static str> {
    let book = db.purpose_page(scope, ask.before, ask.id).ok().flatten().ok_or(UNAVAILABLE)?;
    let now = crate::collector::now_ms();
    if ask.id != 0 {
        let item = book.items.first().filter(|p| ask.includes(p)).ok_or(UNAVAILABLE)?;
        let page = detail(item, now, ask.offset, budget)?;
        seen.push(item.id);
        return Ok(page);
    }
    let mut rows = Vec::new();
    let mut last = None;
    let encode = |rows: &[Value], next: Option<i64>| fits(json!({
        "untrusted":true, "items":rows, "nextBefore":next
    }), budget);
    for (i, item) in book.items.iter().enumerate() {
        if ask.includes(item) {
            let next = (book.more || i + 1 < book.items.len()).then_some(item.id);
            rows.push(json!({"id":item.id, "detail":describe::record(item, now)}));
            if encode(&rows, next).is_none() {
                rows.pop();
                if !rows.is_empty() { return encode(&rows, last).ok_or(SMALL); }
                // One large item must never prevent access to the next.
                rows.push(json!({"id":item.id, "readById":true, "status":describe::status(item, now)}));
                let page = encode(&rows, next).ok_or(SMALL)?;
                seen.push(item.id);
                return Ok(page);
            }
            seen.push(item.id);
        }
        last = Some(item.id);
    }
    encode(&rows, last.filter(|_| book.more)).ok_or(SMALL)
}

impl Aether {
    pub(in crate::aether) fn purpose_read(&self, call: &Call, budget: usize) -> ToolOutcome {
        let result = Ask::parse(&call.args).and_then(|ask| {
            let chat = self.conversation_key().ok_or(UNAVAILABLE)?;
            let turn = self.current_turn_id.lock().unwrap().ok_or(UNAVAILABLE)?;
            let scope = self.thread.portable.purpose_access(&chat, turn).ok_or(UNAVAILABLE)?;
            let db = self.assistant.memory().ok_or(UNAVAILABLE)?;
            let mut seen = Vec::new();
            let page = read(&db, &scope, &ask, budget, &mut seen)?;
            self.mark_local_read_taint();
            self.thread.portable.saw_purposes(&seen);
            Ok(page)
        });
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: result.is_ok(), summary: "consulta de propósitos".into() });
        ToolOutcome::Result(result.unwrap_or_else(str::to_owned))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_before_and_unicode_offsets_reach_every_allowed_fact_without_changing_the_book() {
        let db = Memory::open_in_memory().unwrap();
        let scope = Scope { family:"tui".into(), chat:"tui".into(), project:None, overview:true };
        let mut first = 0;
        for n in 0..38 {
            let id = db.insert_chat_turn("tui", "user", "a", 1+n).unwrap();
            let mut item = Purpose::new(&scope, id, 1+n, format!("Trabajo {n}"));
            if n == 0 {
                first = id;
                for i in 0..4 { item.put(&format!("decision:{i}"), id, 1+n, format!("{}-{i}","árbol 🌳 ".repeat(32))); }
            }
            db.edit_purposes(&scope, id, &[&item], Some(id)).unwrap();
        }
        let mut ask = Ask::default();
        let mut seen = Vec::new();
        loop {
            let text = read(&db, &scope, &ask, 740, &mut seen).unwrap();
            assert!(text.len() <= 740);
            let value: Value = serde_json::from_str(&text).unwrap();
            let Some(next) = value["nextBefore"].as_i64() else { break };
            assert!(ask.before == 0 || next < ask.before);
            ask.before = next;
        }
        assert_eq!(seen.len(), 38);
        assert!(seen.windows(2).all(|w| w[0] > w[1]));
        let mut ask = Ask { id:first, ..Ask::default() };
        let mut full = String::new();
        loop {
            let text = read(&db, &scope, &ask, 600, &mut Vec::new()).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            full.push_str(value["detail"].as_str().unwrap());
            let Some(offset) = value["nextOffset"].as_u64() else { break };
            assert_eq!(offset as usize, full.chars().count());
            ask.offset = offset as usize;
        }
        assert_eq!(full.matches("árbol 🌳").count(), 128);
        assert_eq!(db.purpose_book(&scope).unwrap().unwrap().focus, Some(seen[0]));
        let private = Scope { chat:"private".into(), family:"private".into(), ..scope.clone() };
        assert!(read(&db, &private, &ask, 600, &mut Vec::new()).is_err());
        db.exclude_purposes(&scope, first, true).unwrap();
        assert!(read(&db, &scope, &ask, 600, &mut Vec::new()).is_err());
    }
}
