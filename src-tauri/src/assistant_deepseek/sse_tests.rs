use super::*;
use std::io::Write;

fn frame(delta: Value, finish: Option<&str>) -> String {
    let v = json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
    format!("data: {v}\r\n\r\n")
}
const DONE: &str = "data: [DONE]\n\n";

#[test]
fn sse_wire_preserves_json_usage_and_content_only() {
    let first = r#"{"say":"¿Hola "#;
    let last = r#"🦀?\n\"sí\"","calls":[]}"#;
    let body = format!(": ping\r\n\r\n{}{}{}data: {{\"choices\":[],\n data: \"usage\":{{\"prompt_tokens\":9,\"completion_tokens\":4}}}}\n\n{DONE}",
        frame(json!({"reasoning_content":"secret"}), None), frame(json!({"content":first}),None),
        frame(json!({"content":last}),Some("stop"))).replace("\n data:", "\ndata:");
    let s = serve(200, vec![("Content-Type","text/event-stream".into())],body,0);
    let (p, spend) = provider(&s);
    let mut chunks = Vec::new();
    let reply = p.run_streaming(PROMPT, &AtomicBool::new(false), &limits(), &mut |s| chunks.push(s.to_owned())).unwrap();
    assert_eq!(chunks, [first, last]);
    assert_eq!(reply.response, chunks.concat());
    assert_eq!(serde_json::from_str::<Value>(&reply.response).unwrap()["say"], "¿Hola 🦀?\n\"sí\"");
    let seen = s.seen.lock().unwrap();
    let sent: Value = serde_json::from_str(&seen[0].3).unwrap();
    assert_eq!(sent["stream"], true);
    assert_eq!(sent["stream_options"]["include_usage"], true);
    assert_eq!(sent["response_format"]["type"], "json_object");
    assert!(sent.get("tools").is_none());
    assert_eq!(spend.since(0).input, 9);
    assert_eq!(spend.since(0).output, 4);
    assert_eq!(spend.snapshot(0).last_request.unwrap().request_body_bytes, seen[0].3.len());
    let rows = spend.usage_log().by_provider(0);
    assert_eq!(rows.len(), 1);
    let totals = &rows[0].totals;
    assert_eq!((rows[0].provider.as_str(), rows[0].model.as_str(), totals.calls, totals.usage),
        ("deepseek", p.model().as_str(), 1, reply.usage.unwrap()));
    assert_eq!((totals.usage.input, totals.usage.cache_read), (Some(9), None));
}

#[test]
fn sse_invalid_tool_truncated_or_unfinished_stream_never_commits_spend() {
    let text = frame(json!({"content":"safe"}), None);
    for (wire, code, delivered) in [
        (frame(json!({"tool_calls":[{}],"content":"private"}),None), "tool_use", ""),
        (frame(json!({"function_call":{},"content":"private"}),None), "tool_use", ""),
        (frame(json!({"content":"private"}),Some("tool_calls")), "tool_use", ""),
        (frame(json!({}),Some("length")), "truncated", ""),
        (text.clone() + DONE, "invalid", "safe"),
        (text.clone() + &frame(json!({}),Some("stop")), "invalid", "safe"),
        (text + "data: not-json\n\n", "invalid", "safe"),
        (format!("data: {}", "X".repeat(70*1024)), "invalid", ""),
    ] {
        let s = serve(200, vec![("Content-Type","text/event-stream".into())],wire,0);
        let (p, spend) = provider(&s);
        let mut chunks = String::new();
        let err = p.run_streaming(PROMPT,&AtomicBool::new(false),&limits(),&mut |s| chunks.push_str(s)).unwrap_err();
        assert_eq!((err.code,chunks.as_str()),(code,delivered));
        assert_eq!(spend.since(0).calls,0);
        assert!(spend.usage_log().by_provider(0).is_empty());
    }
}

#[test]
fn sse_cancel_from_callback_drops_remaining_frames() {
    let wire = frame(json!({"content":"first"}),None) + &frame(json!({"content":"last"}),Some("stop")) + DONE;
    let (p, spend) = provider(&serve(200,vec![("Content-Type","text/event-stream".into())],wire,0));
    let stop = AtomicBool::new(false);
    let mut chunks = Vec::new();
    let err = p.run_streaming(PROMPT,&stop,&limits(),&mut |s| { chunks.push(s.to_owned()); stop.store(true,Ordering::SeqCst); }).unwrap_err();
    assert_eq!(chunks,["first"]);
    assert_eq!(err.code,"cancelled");
    assert_eq!(spend.since(0).calls,0);
}

#[test]
fn sse_split_dsml_is_never_emitted_or_stored_even_on_retry() {
    use crate::{aether::{Aether,AetherEvent},assistant::Assistant,monitor::Monitor,store::EventStore};
    let wire = frame(json!({"content":r#"{"say":"Antes <|DS"#}),None)
        + &frame(json!({"content":r#"ML|invoke private-marker>"}"#}),Some("stop")) + DONE;
    let server = serve(200, vec![("Content-Type","text/event-stream".into())],wire,0);
    let (p, _) = provider(&server);
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(10)),Arc::new(p),None,Limits::default()));
    assistant.set_memory(Arc::new(crate::persistence::Memory::open_in_memory().unwrap()));
    let messages = Arc::new(Mutex::new(Vec::new()));
    let seen = messages.clone();
    let chat = Aether::new(assistant,Arc::new(Monitor::new(Arc::new(|_|{}))),Arc::new(move |e| match e {
        AetherEvent::SayDelta { text } | AetherEvent::Say { text, .. } => seen.lock().unwrap().push(text.clone()),
        _ => {}
    }));
    let _ = chat.say("hello");
    assert_eq!(server.hits.load(Ordering::SeqCst),2,"native-tool guard retries only once");
    let messages = messages.lock().unwrap();
    assert!(messages.iter().any(|s| s == "Antes "));
    for text in messages.iter().cloned().chain(chat.history().into_iter().map(|t| t.text)) {
        assert!(!text.contains("<|") && !text.contains("private-marker"));
    }
}

#[test]
fn sse_aether_emits_say_delta_before_server_releases_remainder() {
    use crate::{aether::{Aether,AetherEvent},assistant::Assistant,monitor::Monitor,store::EventStore};
    let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}",http.server_addr());
    let (ack,wait) = std::sync::mpsc::channel();
    let suffix = " café🦀".repeat(1500);
    let expected = format!("Hola{suffix}\nfin");
    let server = std::thread::spawn(move || {
        let rq = http.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let mut w = rq.into_writer();
        let first = frame(json!({"content":r#"{"say":"Hola"#}),None);
        let tail = frame(json!({"content": format!("{suffix}\\nfin\",\"calls\":[]}}")}),Some("stop")) + DONE;
        write!(w,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{first}",first.len()+tail.len()).unwrap();
        w.flush().unwrap();
        let early = wait.recv_timeout(Duration::from_secs(2)).is_ok();
        w.write_all(tail.as_bytes()).unwrap(); w.flush().unwrap();
        early
    });
    let p = DeepseekProvider::with_base(&base,key(),Arc::new(SpendLog::new()));
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(10)),Arc::new(p),None,Limits::default()));
    assistant.set_memory(Arc::new(crate::persistence::Memory::open_in_memory().unwrap()));
    let deltas = Arc::new(Mutex::new(String::new()));
    let events = deltas.clone();
    let aether = Aether::new(assistant,Arc::new(Monitor::new(Arc::new(|_|{}))),Arc::new(move |event| {
        if let AetherEvent::SayDelta { text } = event {
            events.lock().unwrap().push_str(text);
            if text == "Hola" { let _ = ack.send(()); }
        }
    }));
    let reply = aether.say("hello");
    assert!(server.join().unwrap(), "server received SayDelta acknowledgement before completing the SSE body");
    assert_eq!(reply.unwrap().reply,expected);
    assert_eq!(*deltas.lock().unwrap(),expected);
    assert_eq!(aether.history().last().unwrap().text,expected);
}
