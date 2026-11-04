use agent_radar_lib::{
    agy_session::AgyParser,
    agy_watcher::AgyWatcher,
    model::{AgentEvent, Kind, Status},
};
use serde_json::json;
use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
fn row(step: u64, status: &str, body: &str) -> String {
    json!({"step_index":step,"source":"MODEL","type":"GENERIC","status":status,"content":body,"thinking":"HIDDEN","tool_calls":[{"name":"fake"}],"input_tokens":99,"output_tokens":99}).to_string()
}
#[test]
fn independent_finality_floor_and_child_dedup() {
    for capture in [false, true] {
        let mut p = AgyParser::new("parent");
        for state in ["RUNNING", "PENDING", "UNKNOWN", ""] {
            assert!(p
                .parse_line(&row(0, state, "partial"), 1, capture)
                .is_empty());
        }
        for step in 0..8194 {
            let e = p.parse_line(&row(step, "DONE", "plain"), 2, capture);
            assert_eq!(e.len(), 1);
            assert_eq!(e[0].kind, Kind::Observation);
            assert_eq!(e[0].status, Some(Status::Ok));
            assert_eq!(e[0].text.as_deref(), capture.then_some("plain"));
            assert!(
                e[0].tokens.is_none()
                    && e[0].call_id.is_none()
                    && e[0].tool.is_none()
                    && e[0].model.is_none()
            );
        }
        let created =
            |id: &str| format!("Created the following subagent:\n{{\"conversationId\":\"{id}\"}}");
        assert!(p
            .parse_line(&row(0, "DONE", &created("expired-child")), 3, capture)
            .is_empty());
        assert!(p.spawned().is_empty());
        let e = p.parse_line(&row(8194, "ERROR", &"漢".repeat(4001)), 4, capture);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, Kind::Error);
        assert_eq!(e[0].status, Some(Status::Error));
        if capture {
            assert_eq!(e[0].text.as_ref().unwrap().chars().count(), 4000);
            assert!(e[0].text.as_ref().unwrap().ends_with('…'));
        } else {
            assert!(e[0].text.is_none());
        }
        assert!(p
            .parse_line(&row(8194, "DONE", "late"), 5, capture)
            .is_empty());
        assert_eq!(
            p.parse_line(&row(8195, "DONE", &created("fresh-child")), 6, capture)
                .len(),
            1
        );
        assert_eq!(p.spawned()["fresh-child"].parent_session_id, "agy:parent");
        assert!(p
            .parse_line(&row(8195, "DONE", &created("duplicate-child")), 7, capture)
            .is_empty());
        assert_eq!(p.spawned().len(), 1);
        let old=json!({"step_index":8196,"source":"MODEL","type":"ERROR_MESSAGE","status":"ERROR","content":"HIDDEN"}).to_string();
        let e = p.parse_line(&old, 8, capture);
        assert_eq!(e[0].kind, Kind::Error);
        assert!(e[0].text.is_none());
    }
}
#[test]
fn independent_queued_observation_toggle_and_source_preservation() {
    use std::hash::{Hash, Hasher};
    let digest = |bytes: &[u8]| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        h.finish()
    };
    let root = std::env::temp_dir().join(format!("agy-independent-{}", uuid::Uuid::new_v4()));
    let path = root.join("fixture/.system_generated/logs/transcript.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "").unwrap();
    let capture = Arc::new(AtomicBool::new(true));
    let gate = capture.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let copy = seen.clone();
    let w = AgyWatcher::new(
        Arc::new(move |e: AgentEvent| {
            if e.kind == Kind::Observation {
                gate.store(false, Ordering::SeqCst);
            }
            copy.lock().unwrap().push(e);
        }),
        capture,
        vec![root.clone()],
    );
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    for (step, status) in [(1, "DONE"), (2, "ERROR"), (3, "DONE")] {
        writeln!(
            f,
            "{}",
            row(step, status, "<img src=x onerror=alert(1)> literal")
        )
        .unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    w.follow_once();
    w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(
        events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Kind::Observation, Kind::Error, Kind::Observation]
    );
    assert!(events[0]
        .text
        .as_ref()
        .is_some_and(|t| t.starts_with("<img")));
    assert!(events[1..].iter().all(|e| e.text.is_none()));
    assert!(events.iter().all(|e| e.tokens.is_none()
        && e.tool.is_none()
        && e.call_id.is_none()
        && e.model.is_none()
        && e.source.as_deref() == Some("Antigravity CLI")));
    let after = std::fs::read(&path).unwrap();
    assert_eq!(digest(&before), digest(&after));
    assert_eq!(before, after);
    assert!(!serde_json::to_string(&*events).unwrap().contains("HIDDEN"));
    drop(events);
    drop(f);
    w.stop();
    std::fs::remove_dir_all(root).unwrap();
}
