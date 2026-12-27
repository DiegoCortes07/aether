use super::*;

fn key(source: Source, session: &str, actor: Option<&str>) -> StreamKey {
    StreamKey { source, session_id: session.to_owned(), actor_id: actor.map(str::to_owned) }
}

#[test]
fn every_status_round_trips_and_a_failure_reason_never_crosses_the_wire() {
    let snapshot = vec![
        (key(Source::Claude, "a", None), Coverage::Complete), (key(Source::Codex, "b", Some("sub")), Coverage::Partial),
        (key(Source::Pi, "c", None), Coverage::Limited), (key(Source::OpenCode, "d", None), Coverage::Stalled),
        (key(Source::Agy, "e", None), Coverage::Unavailable("private diagnostic /home/x/secret")),
    ];
    let wire = to_wire(&snapshot);
    assert_eq!(wire.iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["complete", "partial", "limited", "stalled", "unavailable"]);
    assert!(!serde_json::to_string(&wire).unwrap().contains("private"));
    let back = from_wire(&wire);
    assert_eq!(back[..4], snapshot[..4]);
    assert_eq!(back[4], (key(Source::Agy, "e", None), Coverage::Unavailable(UNAVAILABLE_TEXT)));
}

#[test]
fn the_stream_list_is_bounded_on_both_ends() {
    let many: Vec<_> = (0..MAX_STREAMS + 50).map(|n| (key(Source::Claude, &format!("s{n}"), None), Coverage::Complete)).collect();
    let wire = to_wire(&many);
    assert_eq!(wire.len(), MAX_STREAMS);
    assert_eq!(wire[MAX_STREAMS - 1].session, format!("s{}", MAX_STREAMS - 1), "the first ones stay, in order");
    let hostile: Vec<_> = (0..MAX_STREAMS + 50).map(|n| FeedStream { source: "claude".into(), session: format!("s{n}"), actor: None, status: "complete".into() }).collect();
    assert_eq!(from_wire(&hostile).len(), MAX_STREAMS, "a peer is not trusted to respect the bound");
}

#[test]
fn a_full_snapshot_does_not_hide_every_stream_of_later_sources() {
    let mut snapshot = Vec::new();
    for (source, count) in [(Source::Claude, 201), (Source::Codex, 55), (Source::Pi, 4),
        (Source::OpenCode, 1), (Source::Agy, 1)] {
        for i in 0..count {
            snapshot.push((key(source, &format!("s{i}"), None), Coverage::Partial));
        }
    }
    let sample = from_wire(&to_wire(&snapshot));
    assert_eq!(sample.len(), MAX_STREAMS);
    for (source, count) in [(Source::Claude, 195), (Source::Codex, 55), (Source::Pi, 4),
        (Source::OpenCode, 1), (Source::Agy, 1)] {
        let streams: Vec<_> = sample.iter().filter(|(k, _)| k.source == source).collect();
        assert_eq!(streams.len(), count);
        assert_eq!(streams[0].0.session_id, "s0");
    }
}

#[test]
fn ids_are_stripped_of_control_characters_and_cut() {
    let long = format!("{}\u{1b}[31m\n", "x".repeat(500));
    let wire = to_wire(&[(key(Source::Codex, &long, Some("a\u{7}b")), Coverage::Complete)]);
    assert_eq!(wire[0].session, "x".repeat(MAX_ID_CHARS));
    assert_eq!(wire[0].actor.as_deref(), Some("ab"));
    let back = from_wire(&[FeedStream { source: "codex".into(), session: "ok\u{0}\r\n".into(), actor: None, status: "complete".into() }]);
    assert_eq!(back[0].0.session_id, "ok");
}

#[test]
fn unknown_sources_and_statuses_are_skipped_never_guessed() {
    let wire = vec![
        FeedStream { source: "gemini".into(), session: "a".into(), actor: None, status: "complete".into() },
        FeedStream { source: "claude".into(), session: "b".into(), actor: None, status: "mystery".into() },
        FeedStream { source: "claude".into(), session: "c".into(), actor: None, status: "complete".into() },
    ];
    assert_eq!(from_wire(&wire), vec![(key(Source::Claude, "c", None), Coverage::Complete)]);
    assert!(to_wire(&[(key(Source::Terminal, "t", None), Coverage::Complete), (key(Source::Unknown, "u", None), Coverage::Complete)]).is_empty());
}

#[test]
fn reading_copies_under_the_lock_and_survives_a_poisoned_one() {
    let snapshot: CoverageSnapshot = std::sync::Arc::new(std::sync::Mutex::new(vec![(key(Source::Agy, "z", None), Coverage::Limited)]));
    assert_eq!(read(&snapshot).len(), 1);
    let poisoner = snapshot.clone();
    let _ = std::thread::spawn(move || { let _guard = poisoner.lock().unwrap(); panic!("synthetic"); }).join();
    assert_eq!(read(&snapshot)[0].status, "limited");
}
