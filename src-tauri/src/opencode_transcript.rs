//! Read-only OpenCode v2 retained messages, not the compacted live context.
use crate::{native_transcript::SessionFilter, opencode_process, pi_transcript};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{process::Command, sync::atomic::AtomicBool, time::Duration};

const CAP: usize = 2 * 1024 * 1024;
const MAX_PAGES: usize = 8192;
/// Provider pages a filtered list reads to fill one page.
const MAX_LIST_FETCHES: usize = 8;
type Getter = dyn Fn(&str) -> Result<Value, String> + Send + Sync;
pub struct OpenCodeTranscriptStore { get: Box<Getter> }
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    source: String, kind: String, session_id: String, page: Option<String>,
    offset: usize, prefix_hash: String, message_id: String, pages: usize, recent: Vec<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListCursor { source: String, kind: String, page: String }
fn token(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}
impl Cursor {
    fn valid(&self, session_id: &str) -> bool {
        self.source == "opencode" && self.kind == "read" && self.session_id == session_id
            && token(session_id,128) && self.pages <= MAX_PAGES && self.recent.len() <= 8
            && self.recent.iter().all(|s| s.len()==16 && s.bytes().all(|b|b.is_ascii_hexdigit()))
            && self.page.as_ref().is_none_or(|p|token(p,4096)) && self.offset <= CAP
            && self.prefix_hash.len()==16 && self.prefix_hash.bytes().all(|b|b.is_ascii_hexdigit())
            && (self.message_id.is_empty() || token(&self.message_id,128))
    }
}
/// Shared source-specific shape check: persistence must never admit arbitrary tool text as a cursor.
pub(crate) fn valid_read_cursor(session_id: &str, raw: &Value) -> bool {
    serde_json::from_value::<Cursor>(raw.clone()).is_ok_and(|c| c.valid(session_id))
}
fn hash(s: &str) -> String {
    format!("{:016x}", s.bytes().fold(14695981039346656037u64, |h,b| (h ^ u64::from(b)).wrapping_mul(1099511628211)))
}
fn next(v: &Value) -> Result<Option<String>, String> {
    match v.get("cursor").and_then(|c| c.get("next")) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if token(s,4096) => Ok(Some(s.clone())),
        _ => Err("invalid provider pagination".into()),
    }
}
fn rows(v: &Value) -> Result<&Vec<Value>, String> { v["data"].as_array().ok_or_else(|| "invalid provider records".into()) }
fn unavailable(list: bool) -> Value {
    let mut out=json!({"source":"opencode","state":"unavailable","next":null,"warnings":["sin datos: OpenCode retained source unavailable or exceeds read limits"]});
    if list {out["sessions"]=json!([]);} else {out["content"]=json!("");out["eof"]=json!(false);}
    out
}
impl Default for OpenCodeTranscriptStore { fn default() -> Self { Self::with_get(cli_get) } }
impl OpenCodeTranscriptStore {
    pub fn with_get<F>(get: F) -> Self where F: Fn(&str) -> Result<Value,String> + Send + Sync + 'static { Self {get:Box::new(get)} }
    fn fetch(&self, uri: &str) -> Result<Value,String> {
        let value=(self.get)(uri)?;
        if value.to_string().len()>CAP {return Err("provider response exceeds read limit".into());}
        Ok(value)
    }
    pub fn list(&self, cursor: Option<Value>, limit: usize) -> Result<Value,String> { self.list_filtered(cursor, limit, &SessionFilter::default()) }
    /// `list` of the sessions that pass `filter`. The provider cannot filter, so a filtered page reads provider pages
    /// (at most `MAX_LIST_FETCHES`) until one holds a match: a page never holds more than `limit` rows and its cursor
    /// continues exactly after the provider page it came from. Out of fetches, it comes back empty with that cursor and a warning.
    pub fn list_filtered(&self, cursor: Option<Value>, limit: usize, filter: &SessionFilter) -> Result<Value,String> {
        if !(1..=50).contains(&limit) {return Err("invalid list limit".into());}
        let mut page=match cursor {
            None=>None,
            Some(v)=>{let c:ListCursor=serde_json::from_value(v).map_err(|_|"invalid list cursor")?;
                if c.source!="opencode" || c.kind!="list" || !token(&c.page,4096) {return Err("invalid list cursor".into());} Some(c.page)}
        };
        for fetched in 1..=MAX_LIST_FETCHES {
            let uri=format!("/api/session?limit={limit}{}",page.as_ref().map(|p|format!("&cursor={p}")).unwrap_or_default());
            let v=match self.fetch(&uri) {Ok(v)=>v,Err(_)=>return Ok(unavailable(true))};
            let records=rows(&v)?;let following=next(&v)?;
            if records.len()>limit || (records.is_empty() && following.is_some()) || (following.is_some() && following==page) {return Err("nonprogressing provider pagination".into());}
            let mut sessions=Vec::new();
            let mut skipped_own=false;
            for r in records {
                let id=r["id"].as_str().filter(|s|token(s,128)).ok_or("invalid provider session")?;
                let dir=r["location"]["directory"].as_str().or_else(|| r["directory"].as_str());
                if dir.is_some_and(crate::assistant::is_assistant_workspace) { skipped_own=true; continue; }
                let mut row=json!({"source":"opencode","id":id});
                if let Some(s)=r["title"].as_str() {row["title"]=pi_transcript::sanitize(&json!(s.chars().take(500).collect::<String>()));}
                if let Some(s)=dir {row["cwd"]=pi_transcript::sanitize(&json!(s.chars().take(500).collect::<String>()));}
                if let Some(parent)=r["parentID"].as_str().filter(|s|token(s,128)) {row["parentSessionId"]=json!(parent);}
                if let Some(updated) = r["time"]["updated"].as_u64() { row["updatedMs"] = json!(updated); }
                if filter.matches(id,row["title"].as_str(),row["cwd"].as_str(),None,row["updatedMs"].as_u64()) {sessions.push(row);}
            }
            if sessions.is_empty() && following.is_some() && fetched<MAX_LIST_FETCHES && (!filter.is_empty() || skipped_own) {page=following;continue;}
            // Out of fetches with provider pages still ahead: not "nothing matches", only "not found yet".
            let unfinished=sessions.is_empty() && following.is_some() && !filter.is_empty();
            let continuation=following.map(|page|json!(ListCursor{source:"opencode".into(),kind:"list".into(),page}));
            let warnings:Vec<String>=if unfinished {vec![format!("scanned {MAX_LIST_FETCHES} provider pages without a match; continue with next or narrow the filter")]} else {Vec::new()};
            return Ok(json!({"source":"opencode","state":if sessions.is_empty(){"empty"}else{"available"},"sessions":sessions,"next":continuation,"warnings":warnings}));
        }
        unreachable!("the loop returns on its last fetch")
    }
    pub fn read(&self, session_id: &str, cursor: Option<Value>, page_chars: usize) -> Result<Value,String> {
        if !token(session_id,128) || !(1..=16384).contains(&page_chars) {return Err("invalid session or page size".into());}
        let mut c=match cursor {
            None=>Cursor{source:"opencode".into(),kind:"read".into(),session_id:session_id.into(),prefix_hash:hash(""),..Cursor::default()},
            Some(v)=>serde_json::from_value(v).map_err(|_|"invalid read cursor")?,
        };
        if !c.valid(session_id) { return Err("invalid read cursor".into()); }
        let query=c.page.as_ref().map(|p|format!("cursor={p}")).unwrap_or_else(||"order=asc".into());
        let v=match self.fetch(&format!("/api/session/{session_id}/message?limit=1&{query}")) {Ok(v)=>v,Err(_)=>return Ok(unavailable(false))};
        let records=rows(&v)?;let following=next(&v)?;
        if records.is_empty() {
            if following.is_some() || c.offset!=0 || !c.message_id.is_empty() {return Err("invalid or stale provider page".into());}
            // OpenCode can end a non-empty history with an empty page after a next cursor.
            let state=if c.pages==0 {"empty"} else {"available"};
            return Ok(json!({"source":"opencode","sessionId":session_id,"state":state,"content":"","next":null,"eof":true,"warnings":[]}));
        }
        if records.len()!=1 || (following.is_some() && following==c.page) {return Err("nonprogressing provider pagination".into());}
        // Probe the provider's final empty page even at the bound; a further real message is Limited.
        if c.pages == MAX_PAGES {
            return Ok(json!({"source":"opencode","sessionId":session_id,"state":"limited",
                "content":"","next":null,"eof":false,"warnings":["sin datos: OpenCode history exceeds 8192 messages"]}));
        }
        let record=&records[0];
        let id=record["id"].as_str().filter(|s|token(s,128)).ok_or("invalid provider message")?;
        if c.pages == 0 && c.offset == 0 && is_own_inference_message(record) {
            return Err("session not found".into());
        }
        if !c.message_id.is_empty() && c.message_id!=id {return Err("stale provider message".into());}
        if c.recent.contains(&hash(id)) {return Err("repeated provider message".into());}
        let text=format!("{}\n",filter_message(record));
        if c.offset>text.len() || !text.is_char_boundary(c.offset) || hash(&text[..c.offset])!=c.prefix_hash {return Err("invalid or stale cursor".into());}
        let end=text[c.offset..].char_indices().nth(page_chars).map_or(text.len(),|(i,_)|c.offset+i);
        let content=text[c.offset..end].to_owned();let finished=end==text.len();let eof=finished && following.is_none();
        if finished {
            let fingerprint=hash(id);
            c.recent.push(fingerprint);if c.recent.len()>8 {c.recent.remove(0);}
            c.pages+=1;c.page=following;c.offset=0;c.prefix_hash=hash("");c.message_id=String::new();
        } else {c.offset=end;c.prefix_hash=hash(&text[..end]);c.message_id=id.into();}
        Ok(json!({"source":"opencode","sessionId":session_id,"order":"asc","state":"available","content":content,
            "next":if eof{Value::Null}else{json!(c)},"eof":eof,"warnings":["filtered retained text; opaque replay/image fields omitted; bounded to 8192 provider pages"]}))
    }
}
// Only known envelope replay/image fields are removed; ordinary tool data is not metadata.
fn is_own_inference_message(record: &Value) -> bool {
    let kind = record["type"].as_str().or_else(|| record["role"].as_str());
    if kind.is_some_and(|k| k != "user") { return false; }
    if record["text"].as_str().is_some_and(crate::assistant::starts_with_inference_marker) {
        return true;
    }
    record["content"].as_array().into_iter().flatten().any(|part| {
        part["type"].as_str().is_none_or(|t| t == "text" || t == "input_text")
            && part["text"].as_str().is_some_and(crate::assistant::starts_with_inference_marker)
    })
}

fn filter_message(record: &Value) -> Value {
    let mut out=pi_transcript::sanitize(record);
    if let (Some(original),Some(parts))=(record["content"].as_array(),out.get_mut("content").and_then(Value::as_array_mut)) {
        for (raw,part) in original.iter().zip(parts.iter_mut()) {
            match raw["type"].as_str() {
                Some("image") => {*part=json!("[image omitted]");},
                Some("reasoning" | "thinking")=>{if let Some(m)=part.as_object_mut(){for key in ["signature","thinkingSignature","encrypted_content"]{m.remove(key);}}},
                Some("tool")=>{
                    let input=&raw["state"]["input"];
                    if pi_transcript::sensitive(&input.to_string()) {
                        if let Some(state)=part.get_mut("state").and_then(Value::as_object_mut){for key in ["content","output","error"] {if state.contains_key(key){state.insert(key.into(),json!("[sensitive tool result withheld]"));}}}
                    } else if let Some(content)=raw["state"].get("content") {part["state"]["content"]=pi_transcript::sanitize_content(content);}
                },_=>{}
            }
        }
    }
    out
}
/// URI input is private to the typed store; this validates again before the CLI boundary.
fn cli_get(uri: &str) -> Result<Value,String> {
    let command=command(uri)?;
    let bytes=opencode_process::run(command,&AtomicBool::new(false),Duration::from_secs(5),CAP).map_err(|_|"OpenCode GET unavailable")?;
    serde_json::from_slice(&bytes).map_err(|_|"invalid OpenCode JSON".into())
}
pub fn command(uri: &str) -> Result<Command,String> {
    let (path,query)=uri.split_once('?').ok_or("invalid GET route")?;
    let session_route=path=="/api/session";
    if !session_route {
        let id=path.strip_prefix("/api/session/").and_then(|p|p.strip_suffix("/message")).filter(|s|token(s,128)).ok_or("invalid GET route")?;
        let _=id;
    }
    let fields:Vec<_>=query.split('&').collect();
    let limit=fields.first().and_then(|s|s.strip_prefix("limit=")).and_then(|s|s.parse::<usize>().ok()).ok_or("invalid GET limit")?;
    if !(1..=if session_route{50}else{1}).contains(&limit) || fields.len()>2 {return Err("invalid GET limit".into());}
    if let Some(field)=fields.get(1) {
        if let Some(cursor)=field.strip_prefix("cursor=") {if !token(cursor,4096){return Err("invalid GET cursor".into());}}
        else if session_route || *field!="order=asc" {return Err("invalid GET query".into());}
    } else if !session_route {return Err("missing GET order or cursor".into());}
    // Reject alternative numeric syntax before interpolation into cmd.exe.
    if fields[0]!=format!("limit={limit}") {return Err("invalid GET limit".into());}
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        let mut cmd=Command::new("cmd.exe");cmd.args(["/d","/s","/c"]).raw_arg(format!("\"opencode.cmd api GET \"{uri}\"\""));Ok(cmd)
    }
    #[cfg(not(windows))] {let mut cmd=Command::new("opencode");cmd.args(["api","GET",uri]);Ok(cmd)}
}

#[cfg(test)]
mod own_inference_tests {
    use super::*;

    #[test]
    fn opencode_retained_store_hides_assistant_workspace_sessions_and_marker_reads() {
        let ws = crate::platform_paths::local_state_dir_or_temp().join("assistant-opencode").to_string_lossy().into_owned();
        let mark = crate::assistant::INFERENCE_MARKER;
        let ws_copy = ws.clone();
        let store = OpenCodeTranscriptStore::with_get(move |uri| match uri {
            "/api/session?limit=2" => Ok(json!({
                "data": [
                    {"id": "ses_motor_1", "directory": ws_copy},
                    {"id": "ses_motor_2", "location": {"directory": ws_copy}},
                ],
                "cursor": {"next": "p2"}
            })),
            "/api/session?limit=2&cursor=p2" => Ok(json!({
                "data": [{"id": "ses_real", "location": {"directory": "C:/work/proj"}}],
                "cursor": {"next": null}
            })),
            "/api/session/ses_motor_mark/message?limit=1&order=asc" => Ok(json!({
                "data": [{"id": "m1", "type": "user", "text": format!("{mark}\nsummarise")}],
                "cursor": {"next": null}
            })),
            "/api/session/ses_real/message?limit=1&order=asc" => Ok(json!({
                "data": [{"id": "m1", "type": "user", "text": format!("explain {mark}")}],
                "cursor": {"next": null}
            })),
            other => Err(format!("unexpected {other}")),
        });

        let listed = store.list(None, 2).unwrap();
        let ids: Vec<&str> = listed["sessions"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["ses_real"]);
        assert!(store.read("ses_motor_mark", None, 4000).is_err());
        assert!(store.read("ses_real", None, 4000).is_ok());
    }
}
