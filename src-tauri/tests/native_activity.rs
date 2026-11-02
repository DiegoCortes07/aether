use agent_radar_lib::{agy_watcher::AgyWatcher, collector::Sink, event_sink, model::{Agent, AgentEvent, Kind}, opencode_watcher::OpenCodeWatcher, store::EventStore};
use serde_json::{json, Value};
use std::{io::Write, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

#[test]
fn native_watchers_share_store_and_public_ui_events() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.tmp/native-activity");
    std::fs::create_dir_all(&root).unwrap();
    let brain = root.join(uuid::Uuid::new_v4().to_string());
    let path = brain.join("same/.system_generated/logs/transcript.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let user = |step: u64, text: &str| json!({"step_index":step,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":text});
    std::fs::write(&path, format!("{}\n", user(0, "HISTORY"))).unwrap();
    let store = Arc::new(EventStore::new(100));
    let emitted = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
    let copy = emitted.clone();
    let sink: Sink = event_sink(store.clone(), Arc::new(move |e| copy.lock().unwrap().push(e)));
    let capture = Arc::new(AtomicBool::new(false));
    let agy = AgyWatcher::new(sink.clone(), capture.clone(), vec![brain]);
    let oc = OpenCodeWatcher::new(sink.clone(), capture.clone());
    let list = json!({"data":[{"id":"same","time":{"created":1}}]});
    let mut records = vec![json!({"id":"history","type":"user","text":"HISTORY"})];
    let poll = |records: &Vec<Value>| oc.poll_with(&mut |p| Ok(if p == "/api/session" { list.clone() } else { json!({"data":records}) }));
    poll(&records); agy.follow_once();
    assert!(store.snapshot().is_empty(), "startup history must not replay");
    let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    for (i, on) in [(1, false), (2, true), (3, false)] {
        capture.store(on, Ordering::SeqCst);
        writeln!(file, "{}", user(i * 2, &format!("agy prompt {i}"))).unwrap();
        writeln!(file, "{}", json!({"step_index":i*2+1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":format!("agy reply {i}"),"thinking":"SECRET"})).unwrap();
        records.extend([
            json!({"id":format!("u{i}"),"type":"user","text":format!("oc prompt {i}")}),
            json!({"id":format!("a{i}"),"type":"assistant","time":{"completed":4},"model":{"providerID":"provider","id":"oc-model"},"tokens":{"input":7,"output":3},"content":[{"type":"reasoning","text":"SECRET"},{"type":"text","text":format!("oc reply {i}")}]}),
            json!({"id":format!("s{i}"),"type":"system","text":"SECRET"}),
        ]);
        agy.follow_once(); poll(&records);
        let events = store.snapshot();
        assert_eq!(events.len(), i as usize * 7); // agy adds a turn end after a tool-free answer
        let latest = &events[events.len()-7..];
        assert_eq!(latest.iter().filter(|e| e.text.is_some()).count(), if on {4} else {0});
        agy.follow_once(); poll(&records);
        assert_eq!(store.snapshot(), events, "repeated polls cannot duplicate events or tokens");
    }
    let events = store.snapshot();
    assert_eq!(events, *emitted.lock().unwrap(), "same ordered events reach store and UI emitter");
    assert_eq!(events.iter().filter_map(|e| e.tokens.as_ref()?.input).sum::<u64>(), 21);
    assert!(events.iter().filter(|e| e.agent == Agent::Agy).all(|e| e.model.is_none() && e.source.as_deref() == Some("Antigravity CLI")));
    assert!(events.iter().filter(|e| e.agent == Agent::Opencode && e.kind == Kind::ModelCall).all(|e| e.model.as_deref() == Some("provider/oc-model")));
    let raw = serde_json::to_string(&events).unwrap();
    assert!(!raw.contains("SECRET") && !raw.contains("HISTORY"));
    // Preservation: existing collector/Pi/Codex events use this very same callback.
    let mut existing = AgentEvent::new(Agent::Agy, "agy:same", 1, Kind::Message);
    existing.source = Some("gentle-shell".into()); existing.model = Some("google/pi-model".into());
    existing.text = Some("Pi reply".into()); sink(existing);
    std::fs::write(root.join("events.json"), serde_json::to_vec(&store.snapshot()).unwrap()).unwrap();
    let before = store.snapshot();
    let restarted = AgyWatcher::new(sink, capture.clone(), vec![path.ancestors().nth(4).unwrap().to_path_buf()]);
    restarted.follow_once();
    let restart_oc = OpenCodeWatcher::new(Arc::new(|_| panic!("restart must baseline history")), capture);
    restart_oc.poll_with(&mut |p| Ok(if p == "/api/session" { list.clone() } else { json!({"data":records}) }));
    assert_eq!(store.snapshot(), before);
    restarted.stop(); restart_oc.stop(); agy.stop(); oc.stop();
    agy.spawn().join().unwrap(); oc.spawn().join().unwrap();
}
