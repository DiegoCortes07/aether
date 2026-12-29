//! Read through the same scoped view as the human turn. The caller can page
//! through every visible item, but cannot change identity, project or state.
use super::{describe, fold, select, Aether, Memory, Purpose, Scope};
use crate::aether::{block, AetherEvent, Call, ToolOutcome};
use crate::persistence::purposes::{PageQuery, View};
use serde_json::{json, Value};

pub(in crate::aether) const TOOL: &str = "purpose_read";
const UNAVAILABLE: &str = "refused: no hay una memoria de propósitos disponible para este turno";
const INVALID: &str = "refused: usa view (pending/all/closed), query y before/cursor; o id y offset, sin cambiar el ámbito";
const SMALL: &str = "refused: no hay espacio para la página solicitada";
const MAX_QUERY_BATCHES: usize = 8;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawAsk {
    view: Option<String>,
    query: Option<String>,
    before: Option<i64>,
    cursor: Option<String>,
    id: Option<i64>,
    offset: Option<usize>,
}

#[derive(Default)]
struct Ask {
    view: View,
    query: Option<String>,
    before: i64,
    cursor: Option<(u64, i64)>,
    id: i64,
    offset: usize,
}

fn parse_cursor(raw: &str) -> Result<Option<(u64, i64)>, &'static str> {
    if raw.is_empty() { return Ok(None); }
    let (touched, root) = raw.split_once(':').ok_or(INVALID)?;
    if root.contains(':') || touched.is_empty() || root.is_empty() { return Err(INVALID); }
    let touched = touched.parse::<u64>().map_err(|_| INVALID)?;
    let root = root.parse::<i64>().map_err(|_| INVALID)?;
    if root <= 0 || i64::try_from(touched).is_err() { return Err(INVALID); }
    Ok(Some((touched, root)))
}

impl Ask {
    fn parse(value: &Value) -> Result<Self, &'static str> {
        let raw: RawAsk = if value.is_null() { RawAsk::default() }
            else if value.is_object() { serde_json::from_value(value.clone()).map_err(|_| INVALID)? }
            else { return Err(INVALID); };
        let before = raw.before.unwrap_or(0);
        let id = raw.id.unwrap_or(0);
        let offset = raw.offset.unwrap_or(0);
        let cursor = match raw.cursor.as_deref() {
            Some(s) => parse_cursor(s)?,
            None => None,
        };
        let view = match raw.view.as_deref() {
            None | Some("all") => View::All,
            Some("pending") => View::Pending,
            Some("closed") => View::Closed,
            _ => return Err(INVALID),
        };
        if before < 0 || id < 0
            || (before != 0 && cursor.is_some())
            || (offset != 0 && id == 0)
            || (id != 0 && (before != 0 || cursor.is_some() || raw.query.as_deref().is_some_and(|q| !q.trim().is_empty())))
            || raw.query.as_deref().is_some_and(|q| q.len() > 256 || q.chars().any(char::is_control))
        { return Err(INVALID); }
        Ok(Self { view, query: raw.query, before, cursor, id, offset })
    }

    fn has_query(&self) -> bool {
        self.query.as_deref().is_some_and(|q| !q.trim().is_empty())
    }

    fn matches_query(&self, item: &Purpose) -> bool {
        let Some(q) = self.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) else { return true };
        let keys = select::terms(q);
        let phrase = fold(q);
        let matches = |s: &str| fold(s).contains(&phrase) || !keys.is_disjoint(&select::terms(s));
        matches(&item.title)
            || item.parts.iter().any(|(key, part)| describe::part_label(key).is_some() && matches(&part.body))
            || item.entries.iter().any(|entry| {
                matches(&entry.summary)
                    || entry.rationale.as_deref().is_some_and(matches)
                    || entry.discarded_alternatives.iter().any(|alt| matches(&alt.option) || matches(&alt.why))
            })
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
    let now = crate::collector::now_ms();
    if ask.id != 0 {
        let book = db.purpose_page(scope, PageQuery { id: ask.id, ..PageQuery::default() })
            .ok().flatten().ok_or(UNAVAILABLE)?;
        let item = book.items.first().ok_or(UNAVAILABLE)?;
        let page = detail(item, now, ask.offset, budget)?;
        seen.push(item.id);
        return Ok(page);
    }
    let use_before = ask.before != 0;
    let max_batches = if ask.has_query() { MAX_QUERY_BATCHES } else { 1 };
    let mut cur_before = ask.before;
    let mut cur_cursor = ask.cursor;
    let mut rows = Vec::new();
    let mut last_id = None;
    let mut last_cursor: Option<String> = None;
    let mut has_more = false;
    let page = |rows: &[Value], next_before: Option<i64>, next_cursor: Option<&str>| json!({
        "untrusted": true,
        "items": rows,
        "nextBefore": next_before,
        "nextCursor": next_cursor,
    });
    for batch in 0..max_batches {
        let book = db.purpose_page(scope, PageQuery {
            view: ask.view,
            before_id: cur_before,
            cursor: cur_cursor,
            id: 0,
        }).ok().flatten().ok_or(UNAVAILABLE)?;
        for (i, item) in book.items.iter().enumerate() {
            let item_cursor = format!("{}:{}", item.touched, item.id);
            let more_after = book.more || i + 1 < book.items.len();
            if ask.matches_query(item) {
                let next_b = more_after.then_some(item.id);
                let next_c = (more_after && !use_before).then_some(item_cursor.as_str());
                rows.push(json!({"id":item.id, "detail":describe::record(item, now)}));
                if fits(page(&rows, next_b, next_c), budget).is_none() {
                    rows.pop();
                    if !rows.is_empty() {
                        let prev_c = (!use_before).then_some(last_cursor.as_deref()).flatten();
                        return fits(page(&rows, last_id, prev_c), budget).ok_or(SMALL);
                    }
                    // One large item must never prevent access to the next.
                    rows.push(json!({"id":item.id, "readById":true, "status":describe::status(item, now)}));
                    let page = fits(page(&rows, next_b, next_c), budget).ok_or(SMALL)?;
                    seen.push(item.id);
                    return Ok(page);
                }
                seen.push(item.id);
            }
            last_id = Some(item.id);
            last_cursor = Some(item_cursor);
        }
        has_more = book.more;
        if !book.more || !rows.is_empty() || batch + 1 == max_batches { break; }
        let Some(tail) = book.items.last() else { break };
        if use_before {
            cur_before = tail.id;
        } else {
            cur_cursor = Some((tail.touched, tail.id));
        }
    }
    let next_b = last_id.filter(|_| has_more);
    let next_c = if has_more && !use_before { last_cursor.as_deref() } else { None };
    let result = page(&rows, next_b, next_c);
    if rows.is_empty() {
        // Only describe the visible scan. Neither peek outside the scope nor drop a cursor
        // to make room for a hint when the original empty envelope just fits.
        let reason = match ask.view {
            _ if has_more => "scan_continues",
            _ if last_id.is_some() => "no_match",
            _ if use_before || ask.cursor.is_some() => "end_of_view",
            View::Pending => "no_pending",
            View::Closed => "no_closed",
            View::All => "no_visible_memory",
        };
        let mut hinted = result.clone();
        hinted["emptyReason"] = json!(reason);
        if let Some(text) = fits(hinted, budget) { return Ok(text); }
    }
    fits(result, budget).ok_or(SMALL)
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
    fn empty_query_page_preserves_cursor_and_fits_the_original_minimum_budget() {
        let db = Memory::open_in_memory().unwrap();
        let scope = Scope { family:"tui".into(), chat:"tui".into(), project:None, overview:true };
        let minimum = json!({"untrusted":true,"items":[],"nextBefore":null,"nextCursor":null}).to_string();
        let budget = block(&minimum, "tool_results").len();
        assert_eq!(read(&db, &scope, &Ask::default(), budget, &mut vec![]).unwrap(), minimum);
        for n in 0..=256 {
            let id = db.insert_chat_turn("tui", "user", "a", n + 1).unwrap();
            let mut item = Purpose::new(&scope, id, n + 1, if n == 0 { "zafiro" } else { "otro" }.to_owned());
            item.put("state", id, n + 1, "done");
            db.edit_purposes(&scope, id, &[&item], Some(id)).unwrap();
        }
        let search = |args| {
            let page = read(&db, &scope, &Ask::parse(&args).unwrap(), 2_000, &mut vec![]).unwrap();
            serde_json::from_str::<Value>(&page).unwrap()
        };
        let first = search(json!({"query":"zafiro"}));
        assert_eq!(first["items"], json!([]));
        assert_eq!(first["emptyReason"], "scan_continues");
        assert!(first["nextCursor"].is_string());
        let next = search(json!({"query":"zafiro","cursor":first["nextCursor"]}));
        assert!(next["items"][0]["detail"].as_str().unwrap().contains("zafiro"));
    }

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

    #[test]
    fn null_args_composite_cursor_id_view_bypass_and_multi_batch_query_scan_work() {
        // Explicit JSON null values must be accepted as defaults.
        let parsed = Ask::parse(&json!({"view": null, "query": null, "before": null, "cursor": null, "id": null, "offset": null})).unwrap();
        assert_eq!((parsed.before, parsed.id, parsed.offset, parsed.cursor), (0, 0, 0, None));
        assert!(Ask::parse(&json!({"before": 5, "cursor": "10:5"})).is_err());
        assert!(Ask::parse(&json!({"cursor": "not-a-cursor"})).is_err());
        assert!(Ask::parse(&json!({"id": 2, "cursor": "10:2"})).is_err());

        let db = Memory::open_in_memory().unwrap();
        let scope = Scope { family: "tui".into(), chat: "tui".into(), project: None, overview: true };
        let mut needle_id = 0;
        let mut closed_id = 0;
        for n in 0..90u64 {
            let id = db.insert_chat_turn("tui", "user", "a", 10 + n).unwrap();
            let title = if n == 5 { needle_id = id; "Configurar clúster zafiro".into() } else { format!("Tarea ordinaria {n}") };
            let mut item = Purpose::new(&scope, id, 10 + n, title);
            if n == 2 {
                closed_id = id;
                item.put("state", id, 10 + n, "done");
            }
            db.edit_purposes(&scope, id, &[&item], Some(id)).unwrap();
        }
        // Buried past batch 1 (32 items), multi-batch query scan finds it on call 1 with zero empty pages.
        let ask = Ask::parse(&json!({"view": "pending", "query": "zafiro", "before": null})).unwrap();
        let mut seen = Vec::new();
        let page = read(&db, &scope, &ask, 4000, &mut seen).unwrap();
        let v: Value = serde_json::from_str(&page).unwrap();
        assert_eq!(seen, vec![needle_id]);
        assert_eq!(v["items"].as_array().unwrap().len(), 1);
        assert!(v["items"][0]["detail"].as_str().unwrap().contains("zafiro"));

        // Passing view:"pending" with id of a closed goal still succeeds (VISIBLE only).
        let ask_closed = Ask::parse(&json!({"view": "pending", "id": closed_id, "offset": null})).unwrap();
        let closed_detail = read(&db, &scope, &ask_closed, 4000, &mut Vec::new()).unwrap();
        assert!(closed_detail.contains("Tarea ordinaria 2") && closed_detail.contains("terminado"), "{closed_detail}");

        // Touch the needle so it rises to the front, then page with nextCursor without duplicates.
        let mut refreshed = db.purpose_book(&scope).unwrap().unwrap().items.into_iter().find(|p| p.id == needle_id).unwrap();
        let bump = db.insert_chat_turn("tui", "user", "avance", 500).unwrap();
        refreshed.put("progress", bump, 500, "avance zafiro");
        db.edit_purposes(&scope, bump, &[&refreshed], Some(needle_id)).unwrap();

        let mut cur: Option<String> = None;
        let mut cursor_seen = Vec::new();
        loop {
            let ask = Ask::parse(&json!({"view": "pending", "cursor": cur})).unwrap();
            let text = read(&db, &scope, &ask, 1800, &mut cursor_seen).unwrap();
            let val: Value = serde_json::from_str(&text).unwrap();
            cur = val["nextCursor"].as_str().map(str::to_owned);
            if cur.is_none() { break; }
        }
        assert_eq!(cursor_seen.first().copied(), Some(needle_id), "recently touched purpose must come first");
        assert_eq!(cursor_seen.len(), 89, "all 89 pending purposes visited via cursor (1 closed excluded)");
        let unique: std::collections::BTreeSet<_> = cursor_seen.iter().copied().collect();
        assert_eq!(unique.len(), 89);
    }
}
