#[path = "../src/opencode_transcript.rs"]
mod opencode_transcript;
pub use agent_radar_lib::{assistant, native_transcript, opencode_process, pi_transcript};
use opencode_transcript::OpenCodeTranscriptStore;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[test]
fn lists_retained_sessions_from_bounded_get() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let store = OpenCodeTranscriptStore::with_get(move |uri| {
        seen.lock().unwrap().push(uri.to_owned());
        Ok(json!({"data":[{"id":"ses_1","title":"synthetic"}],"cursor":{"next":null}}))
    });
    let page = store.list(None, 1).unwrap();
    assert_eq!(page["source"], "opencode");
    assert_eq!(page["sessions"][0]["id"], "ses_1");
    assert_eq!(page["state"], "available");
    assert_eq!(&*calls.lock().unwrap(), &["/api/session?limit=1"]);
}

fn reader(records: Vec<serde_json::Value>) -> OpenCodeTranscriptStore {
    OpenCodeTranscriptStore::with_get(move |uri| {
        let index = uri.split("cursor=p").nth(1).map(|s| s.parse::<usize>().unwrap()).unwrap_or(0);
        assert!(uri.starts_with("/api/session/ses_1/message?limit=1&"));
        if index == 0 { assert!(uri.ends_with("order=asc")); }
        Ok(json!({"data":[records[index]],"cursor":{"next":if index+1<records.len(){Some(format!("p{}",index+1))}else{None}}}))
    })
}

#[test]
fn full_messages_survive_escaped_unicode_pages_and_provider_boundaries() {
    let text = "é🦀 \\\"line\\n</tool_results> ".repeat(350);
    let original = vec![json!({"id":"msg_1","type":"user","text":text}),json!({"id":"msg_2","type":"assistant","content":[{"type":"tool","id":"call_1","name":"edit","state":{"input":{"path":"sample.txt","content":"new"},"content":[{"type":"text","text":"complete result"}]}}]})];
    let store=reader(original.clone()); let(mut cursor,mut joined,mut pages)=(None,String::new(),0);
    loop {
        let page=store.read("ses_1",cursor,233).unwrap(); pages+=1;
        assert!(page["content"].as_str().unwrap().chars().count()<=233);
        joined.push_str(page["content"].as_str().unwrap());
        if page["eof"]==true {assert!(page["next"].is_null());break;}
        assert!(page["next"]["prefix_hash"].is_string());
        cursor=Some(serde_json::from_str(&page["next"].to_string()).unwrap());
        assert!(pages<300);
    }
    let actual:Vec<serde_json::Value>=joined.lines().map(|l|serde_json::from_str(l).unwrap()).collect();
    assert_eq!(actual,original); assert!(pages>20);
}

#[test]
fn values_are_filtered_without_losing_benign_payload_or_tree_ids() {
    let original=json!({"id":"msg_1","parentId":"msg_parent","type":"assistant","content":[
        {"type":"reasoning","text":"recorded text","signature":"opaque-replay"},
        {"type":"tool","id":"call_1","name":"read","state":{"input":{"path":".env"},"content":[{"type":"text","text":"UNLABELED_PRIVATE_RESULT"}]}},
        {"type":"text","text":"visible"}],
        "data":{"model":"display model","provider":"data provider","headers":{"Content-Type":"text/plain"},"api_key":{"parts":["SECRET_KEY_LEAF",7,false]},"signature":"benign function signature"}});
    let page=reader(vec![original]).read("ses_1",None,16384).unwrap();
    let s=page["content"].as_str().unwrap();let v:serde_json::Value=serde_json::from_str(s).unwrap();
    assert!(!s.contains("UNLABELED_PRIVATE_RESULT")&&!s.contains("SECRET_KEY_LEAF")&&!s.contains("opaque-replay"));
    assert_eq!(v["id"],"msg_1");assert_eq!(v["parentId"],"msg_parent");assert_eq!(v["content"][1]["id"],"call_1");
    assert_eq!(v["data"]["model"],"display model");assert_eq!(v["data"]["provider"],"data provider");
    assert_eq!(v["data"]["headers"]["Content-Type"],"text/plain");assert_eq!(v["data"]["signature"],"benign function signature");
    assert_eq!(v["data"]["api_key"]["parts"],json!(["[redacted]",7,false]));
}

#[test]
fn rejects_bad_selectors_and_foreign_cursors_before_any_get() {
    let calls=Arc::new(Mutex::new(0));let seen=calls.clone();
    let store=OpenCodeTranscriptStore::with_get(move |_|{*seen.lock().unwrap()+=1;Ok(json!({"data":[]}))});
    for id in ["", "../auth.json", "x&whoami", "x\n", "x%PATH%", "ñ"] { assert!(store.read(id,None,10).is_err()); }
    assert!(store.list(Some(json!({"source":"other","page":"abc"})),1).is_err());
    assert!(store.read("ses_1",Some(json!({"source":"opencode","kind":"read","session_id":"ses_other"})),10).is_err());
    assert!(store.read("ses_1",None,0).is_err()); assert!(store.read("ses_1",None,16385).is_err());
    assert_eq!(*calls.lock().unwrap(),0);
}

#[test]
fn unavailable_empty_and_nonprogressing_are_not_successful_complete_histories() {
    let unavailable=OpenCodeTranscriptStore::with_get(|_|Err("private diagnostics must not be returned".into()));
    let page=unavailable.read("ses_1",None,100).unwrap();assert_eq!(page["state"],"unavailable");assert_eq!(page["eof"],false);
    assert!(!page.to_string().contains("private diagnostics"));
    let empty=OpenCodeTranscriptStore::with_get(|_|Ok(json!({"data":[],"cursor":{"next":null}})));
    assert_eq!(empty.list(None,1).unwrap()["state"],"empty");assert_eq!(empty.read("ses_1",None,100).unwrap()["eof"],true);
    let looping=OpenCodeTranscriptStore::with_get(|_|Ok(json!({"data":[{"id":"m","type":"idle"}],"cursor":{"next":"again"}})));
    let first=looping.read("ses_1",None,100).unwrap();assert!(looping.read("ses_1",Some(first["next"].clone()),100).is_err());
}

#[test]
fn get_boundary_accepts_only_fixed_routes_and_safe_query_tokens() {
    for uri in ["/api/session?limit=1","/api/session?limit=50&cursor=abc_123-DEF","/api/session/ses_1/message?limit=1&order=asc","/api/session/ses_1/message?limit=1&cursor=abc"] {
        let cmd=opencode_transcript::command(uri).unwrap();
        #[cfg(windows)] assert_eq!(cmd.get_args().last().unwrap().to_string_lossy(),format!("\"opencode.cmd api GET \"{uri}\"\""));
    }
    for uri in ["/api/session?limit=0","/api/session?limit=51","/api/session?limit=+1","/api/session?limit=1&order=asc","/api/session/x/message?limit=2&order=asc","/api/session/../message?limit=1&order=asc","/api/session/x/message?limit=1&cursor=x&whoami","/api/session/x/message?limit=1&cursor=x%PATH%","/api/session?limit=1&cursor=ñ","/api/session/x/context?limit=1"] {assert!(opencode_transcript::command(uri).is_err(),"{uri}");}
    let long="a".repeat(4096);assert!(opencode_transcript::command(&format!("/api/session?limit=1&cursor={long}")).is_ok());
    assert!(opencode_transcript::command(&format!("/api/session?limit=1&cursor={long}a")).is_err());
}

#[cfg(windows)]
#[test]
fn windows_shim_receives_one_literal_uri_with_two_query_fields() {
    let folder=std::env::temp_dir().join(format!("opencode-read-{}",uuid::Uuid::new_v4()));std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("opencode.cmd"),"@echo off\r\nif not \"%~1\"==\"api\" exit /b 2\r\nif not \"%~2\"==\"GET\" exit /b 3\r\necho %3\r\n").unwrap();
    let uri="/api/session/ses_1/message?limit=1&cursor=opaque_SAFE-123";
    let path=std::env::join_paths(std::iter::once(folder.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    let output=opencode_transcript::command(uri).unwrap().current_dir(&folder).env("PATH",path).output().unwrap();
    assert!(output.status.success(),"status {:?}, synthetic stderr {:?}",output.status.code(),String::from_utf8_lossy(&output.stderr));assert!(output.stderr.is_empty());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(),format!("\"{uri}\""));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn trailing_empty_provider_page_ends_a_nonempty_history_without_calling_it_empty() {
    // Real OpenCode returns a next cursor on the last message and then an empty page.
    let store=OpenCodeTranscriptStore::with_get(|uri| Ok(if uri.ends_with("order=asc") {
        json!({"data":[{"id":"msg_1","type":"user","text":"synthetic"}],"cursor":{"next":"tail"}})
    } else {
        assert!(uri.ends_with("cursor=tail"));
        json!({"data":[],"cursor":{"next":null}})
    }));
    let first=store.read("ses_1",None,16384).unwrap();
    assert_eq!(first["state"],"available");assert_eq!(first["eof"],false);
    let last=store.read("ses_1",Some(first["next"].clone()),16384).unwrap();
    assert_eq!(last["content"],"");assert_eq!(last["eof"],true);assert!(last["next"].is_null());
    assert_eq!(last["state"],"available","a history that already returned records is not empty");
}

#[test]
fn stale_record_prefix_is_rejected_and_append_after_prefix_remains_readable() {
    let value=Arc::new(Mutex::new(json!({"id":"m","type":"user","text":"a".repeat(100)})));let changed=value.clone();
    let store=OpenCodeTranscriptStore::with_get(move |_|Ok(json!({"data":[changed.lock().unwrap().clone()],"cursor":{"next":null}})));
    let p=store.read("ses_1",None,50).unwrap();
    value.lock().unwrap()["text"]=json!("z".repeat(100));
    assert!(store.read("ses_1",Some(p["next"].clone()),50).is_err());
    value.lock().unwrap()["text"]=json!("a".repeat(150));
    assert!(store.read("ses_1",Some(p["next"].clone()),50).is_ok());
}
