//! Synthetic extractor facts only. All assertions use Memory's public interface, never SQL.
use super::agent_digest::*;
use super::{AutonomySettings, EngineSettings, Memory, DB_FILE};
use crate::agent_digest::extract::{Confidence, Record, Source};
use crate::model::{Agent, AgentEvent, Kind};

const NOW: u64 = 4_000_000_000;
const SECRET: &str = "sk-syntheticCredential987654321";

fn input(sequence: u64, timestamp_ms: u64) -> AgentDigestInput {
    AgentDigestInput {
        pointer: SourcePointer { source: Source::Claude, session_id: "session-a".into(),
            actor_id: Some("actor-a".into()), call_id: Some(format!("call-{sequence}")), sequence },
        timestamp_ms,
        record: Record { source: Source::Claude, session_id: "session-a".into(),
            call_id: Some(format!("call-{sequence}")), command: Some("cargo test".into()),
            exit_code: Some(-9), errors: vec!["error: test failed".into()],
            traces: vec!["at run (src/lib.rs:7)\nprivate second trace line".into()],
            files_modified: vec!["src/lib.rs".into()], confidence: Confidence::Structured },
    }
}
fn insert(m: &Memory, i: &AgentDigestInput) {
    m.agent_store_insert(i, NOW, AgentDigestPolicy::default()).unwrap();
}
fn rows(m: &Memory) -> Vec<AgentDigestRow> { m.agent_store_rows(100).unwrap() }

#[test]
fn agent_store_pointer_ids_are_bounded_without_partial_writes() {
    let m = Memory::open_in_memory().unwrap();
    insert(&m, &input(0, NOW));
    let before = rows(&m);
    for field in 0..3 {
        let mut bad = input(1, NOW);
        let oversized = "界".repeat(257);
        match field {
            0 => { bad.pointer.session_id = oversized.clone(); bad.record.session_id = oversized; }
            1 => { bad.pointer.actor_id = Some(oversized); }
            _ => { bad.pointer.call_id = Some(oversized.clone()); bad.record.call_id = Some(oversized); }
        }
        assert_eq!(m.agent_store_insert(&bad, NOW, AgentDigestPolicy::default()), Err(INVALID_INPUT.into()));
        assert_eq!(rows(&m), before);
    }
    let mut boundary = input(1, NOW);
    boundary.pointer.actor_id = Some("界".repeat(256));
    insert(&m, &boundary);
    assert_eq!(rows(&m)[0].id, 2, "rejected oversized IDs must not consume a row ID");
    assert_eq!(rows(&m)[0].pointer.actor_id, boundary.pointer.actor_id);
}

#[test]
fn agent_store_roundtrip_reopens_exact_redacted_fields() {
    // Same fresh UUID-owned temp directory pattern as persistence/tests.rs::scratch.
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-agent-store-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(DB_FILE);
    let mut i = input(0, NOW);
    i.record.command = Some(format!("cargo test --token {SECRET}"));
    i.record.errors = vec![format!("error: token={SECRET}")];
    i.record.traces = vec![format!("at run token={SECRET}\nprivate second trace line")];
    i.record.files_modified = vec![format!("src/token={SECRET}")];
    let expected = AgentDigestRow {
        id: 1, pointer: i.pointer.clone(), timestamp_ms: NOW,
        command_head: Some("cargo test --token [redacted]".into()), exit_code: Some(-9),
        summary: "Tool evidence: exit -9; errors 1; traces 1; files 1".into(),
        error_excerpt: "error: token=[redacted] at run token=[redacted]".into(),
        files_modified: vec!["src/token=[redacted]".into()], confidence: Confidence::Structured,
    };
    {
        let m = Memory::open(&path).unwrap();
        insert(&m, &i);
        assert_eq!(rows(&m), vec![expected.clone()]);
        assert!(m.agent_store_rows(0).unwrap().is_empty());
    }
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(rows(&m), vec![expected]);
        let visible = format!("{:?}", rows(&m));
        assert!(!visible.contains(SECRET));
        assert!(!visible.contains("private second trace line"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn agent_store_path_glued_secrets_are_masked_before_persisting() {
    // Synthetic strings only: these paths are never opened. Disk-byte verification is separate;
    // this contract exercises the public stored-row view for every persisted free-text field.
    let cases = [
        (format!("/tmp/{SECRET}.log"), "/tmp/result.log", "/tmp/result.log"),
        (format!("C:\\work\\{SECRET}.rs"), "C:\\work\\result.rs",
            if cfg!(windows) { "c:/work/result.rs" } else { "C:/work/result.rs" }),
        (format!("https://docs.example/path/{SECRET}.html"),
            "https://docs.example/path/result.html", "https://docs.example/path/result.html"),
        (format!("/tmp/backup.{SECRET}.txt"), "/tmp/backup.result.txt", "/tmp/backup.result.txt"),
    ];
    for (path, normal, normalized) in cases {
        let m = Memory::open_in_memory().unwrap();
        let mut baseline = input(0, NOW);
        baseline.record.command = Some(format!("cat {normal}"));
        baseline.record.errors = vec![format!("error: {normal}")];
        baseline.record.traces = vec![format!("at {normal}\nSECOND_TRACE_MUST_NOT_PERSIST")];
        baseline.record.files_modified = vec![normal.into()];
        insert(&m, &baseline);
        let r = rows(&m).remove(0);
        assert_eq!(r.command_head, Some(format!("cat {normal}")));
        assert_eq!(r.error_excerpt, format!("error: {normal} at {normal}"));
        assert_eq!(r.files_modified, vec![normalized]);

        for padded in [false, true] {
            let mut i = input(if padded { 2 } else { 1 }, NOW);
            // With padding, the original key crosses each cap. Redact the complete path first,
            // rather than persisting a recognizable key prefix cut from an unrecognized token.
            let command_pad = if padded { format!("{} ", "界".repeat(80)) } else { String::new() };
            let error_pad = if padded { format!("{} ", "界".repeat(260)) } else { String::new() };
            let file_pad = if padded { format!("{}/", "界".repeat(225)) } else { String::new() };
            i.record.command = Some(format!("cat {command_pad}{path}"));
            i.record.errors = vec![format!("error: {error_pad}{path}")];
            i.record.traces = vec![format!("at {path}\nSECOND_TRACE_MUST_NOT_PERSIST")];
            i.record.files_modified = vec![format!("{file_pad}{path}"), normal.into()];
            insert(&m, &i);
            let r = rows(&m).remove(0);
            assert_eq!(r.pointer, i.pointer);
            assert_eq!(r.summary, "Tool evidence: exit -9; errors 1; traces 1; files 2");
            let command = r.command_head.as_ref().unwrap();
            assert!(command.chars().count() <= COMMAND_CHARS);
            assert!(r.error_excerpt.chars().count() <= EXCERPT_CHARS);
            assert!(r.files_modified.iter().all(|s| s.chars().count() <= FILE_CHARS));
            assert_eq!(r.files_modified.len(), 2);
            assert_eq!(r.files_modified[1], normalized);
            for field in [command.as_str(), r.error_excerpt.as_str(), r.files_modified[0].as_str()] {
                let lower = field.to_ascii_lowercase();
                assert!(!field.contains(SECRET), "full credential survived in a stored field");
                assert!(!lower.contains(SECRET.to_ascii_lowercase().as_str()), "normalized credential survived");
                assert!(!lower.contains("sk-s"), "recognizable credential prefix survived a cap");
                assert!(field.contains("[red"), "mask placeholder missing from stored field");
                assert!(!field.chars().any(char::is_control));
                if !padded { assert!(field.contains("[redacted]")); }
            }
            assert!(!r.error_excerpt.contains("SECOND_TRACE_MUST_NOT_PERSIST"));
            if !padded { assert!(r.error_excerpt.contains(" at "), "first trace line must remain"); }
        }
    }
}

#[test]
fn agent_store_uuid_origins_roundtrip_verbatim() {
    let m = Memory::open_in_memory().unwrap();
    // Canonical 8-4-4-4-12 UUIDs, including uppercase/mixed-case forms. These are origin IDs,
    // not interchangeable hashes: a reader must receive exactly the ID the source supplied.
    let ids = ["123e4567-e89b-42d3-a456-426614174000",
        "B47AC10B-58CC-4372-A567-0E02B2C3D479", "Aa3e4567-E89b-42D3-a456-426614174002"];
    for (sequence, source) in [Source::Claude, Source::Codex, Source::Terminal].into_iter().enumerate() {
        let mut i = input(sequence as u64, NOW);
        i.pointer.source = source;
        i.record.source = source;
        // Rotate casing through every identity field, not just actor/call.
        i.pointer.session_id = ids[sequence].into();
        i.pointer.actor_id = Some(ids[(sequence + 1) % 3].into());
        i.pointer.call_id = Some(ids[(sequence + 2) % 3].into());
        i.record.session_id = i.pointer.session_id.clone();
        i.record.call_id = i.pointer.call_id.clone();
        insert(&m, &i);
        let stored = rows(&m);
        assert_eq!(stored.len(), sequence + 1);
        assert_eq!(stored[0].pointer, i.pointer, "origin IDs must survive verbatim, including case");
        assert_eq!(stored[0].id, sequence as i64 + 1);
        assert_eq!(stored[0].timestamp_ms, NOW);
        assert_eq!(stored[0].command_head.as_deref(), Some("cargo test"));
        assert_eq!(stored[0].exit_code, Some(-9));
    }
}

#[test]
fn agent_store_uuid_exception_does_not_allow_credentials_or_noncanonical_uuid_shapes() {
    // Keep rejection independent of UUID acceptance so failures cannot hide behind its first insert.
    let values = [
        SECRET.to_owned(), format!("backup.{SECRET}"), format!("backup.{SECRET}.txt"),
        "sk-123e4567-e89b-42d3-a456-426614174000".into(),
        "{123e4567-e89b-42d3-a456-426614174000}".into(),
        "123e4567e89b42d3a456426614174000".into(),
        "123e4567-e89b-42d3-a456-4266141740000".into(),
        "123e4567-e89b-42d3-a456-42661417400Z".into(),
        "123e456-7e89b-42d3-a456-426614174000".into(),
    ];
    for value in values {
        for field in 0..3 {
            let mut bad = input(1, NOW);
            match field {
                0 => { bad.pointer.session_id = value.clone(); bad.record.session_id = value.clone(); }
                1 => { bad.pointer.actor_id = Some(value.clone()); }
                _ => { bad.pointer.call_id = Some(value.clone()); bad.record.call_id = Some(value.clone()); }
            }
            rejected_unchanged(bad, NOW, AgentDigestPolicy::default());
        }
    }
}

#[test]
fn agent_store_redacts_complete_values_before_every_cap() {
    let m = Memory::open_in_memory().unwrap();
    let mut i = input(0, NOW);
    // The sensitive token begins before, but finishes after, each character cap.
    // Truncating first leaves an unrecognizable, still-private prefix behind.
    i.record.command = Some(format!("{} {SECRET}", "界".repeat(114)));
    i.record.errors = vec![format!("{} {SECRET}", "界".repeat(294))];
    i.record.traces.clear();
    i.record.files_modified = vec![format!("{} token={SECRET}", "界".repeat(240))];
    insert(&m, &i);
    let r = rows(&m).remove(0);
    assert_eq!(r.command_head, Some(format!("{} [red…", "界".repeat(114))));
    assert_eq!(r.error_excerpt, format!("{} [red…", "界".repeat(294)));
    assert_eq!(r.files_modified, vec![format!("{} token=[redacted]", "界".repeat(240))]);
    assert_eq!(r.command_head.as_ref().unwrap().chars().count(), COMMAND_CHARS);
    assert_eq!(r.error_excerpt.chars().count(), EXCERPT_CHARS);
    assert!(!format!("{r:?}").contains("sk-s"));
}

#[test]
fn agent_store_excerpt_unicode_boundary_and_single_line_are_not_byte_caps() {
    let m = Memory::open_in_memory().unwrap();
    for (seq, n) in [(0, 299), (1, 300), (2, 301)] {
        let mut i = input(seq, NOW);
        i.record.errors = vec!["界".repeat(n)];
        i.record.traces.clear();
        insert(&m, &i);
        let r = rows(&m).remove(0);
        let expected = if n <= 300 { "界".repeat(n) } else { format!("{}…", "界".repeat(299)) };
        assert_eq!(r.error_excerpt, expected);
        assert_eq!(r.error_excerpt.chars().count(), n.min(300));
    }
    let mut i = input(3, NOW);
    i.record.command = Some("cargo\n test\t--quiet".into());
    i.record.errors = vec!["error:\n bad\tinput\u{7}".into()];
    i.record.traces = vec!["at first\nat second".into(), "at other\nat hidden".into()];
    insert(&m, &i);
    let r = rows(&m).remove(0);
    assert_eq!(r.command_head.as_deref(), Some("cargo test --quiet"));
    assert_eq!(r.error_excerpt, "error: bad input at first at other");
    assert_eq!(r.summary, "Tool evidence: exit -9; errors 1; traces 2; files 1");
}

#[test]
fn agent_store_files_are_redacted_normalized_and_bounded() {
    let m = Memory::open_in_memory().unwrap();
    let mut i = input(0, NOW);
    i.record.files_modified = (0..55).map(|n| format!("src\\file{n}.rs/")).collect();
    i.record.files_modified[0] = "界".repeat(261);
    i.record.files_modified[1] = format!("src/token={SECRET}");
    insert(&m, &i);
    let r = rows(&m).remove(0);
    assert_eq!(r.files_modified.len(), MAX_FILES);
    assert_eq!(r.files_modified[0], format!("{}…", "界".repeat(259)));
    assert_eq!(r.files_modified[0].chars().count(), FILE_CHARS);
    assert_eq!(r.files_modified[1], "src/token=[redacted]");
    assert_eq!(r.files_modified[2], "src/file2.rs");
    assert!(!format!("{r:?}").contains(SECRET));
}

#[test]
fn agent_store_cap_discards_oldest_and_default_is_twenty_thousand() {
    let defaults = AgentDigestPolicy::default();
    assert_eq!(defaults.max_rows, 20_000);
    assert_eq!(defaults.retention_ms, 30 * 24 * 60 * 60 * 1_000);
    let m = Memory::open_in_memory().unwrap();
    let policy = AgentDigestPolicy { max_rows: 2, ..defaults };
    // Arrival order is not event age; pruning must not just delete the first inserted row.
    for (seq, age) in [(0, 10), (1, 30), (2, 20)] {
        m.agent_store_insert(&input(seq, NOW - age), NOW, policy).unwrap();
    }
    assert_eq!(rows(&m).iter().map(|r| r.pointer.sequence).collect::<Vec<_>>(), vec![0, 2]);
    assert_eq!(m.agent_store_rows(1).unwrap(), rows(&m)[..1]);
}

#[test]
fn agent_store_retention_uses_supplied_clock_and_keeps_exact_boundary() {
    let m = Memory::open_in_memory().unwrap();
    let policy = AgentDigestPolicy { max_rows: 10, retention_ms: 100 };
    for (seq, age) in [(0, 101), (1, 100), (2, 99)] {
        m.agent_store_insert(&input(seq, NOW - age), NOW, policy).unwrap();
    }
    assert_eq!(rows(&m).iter().map(|r| r.pointer.sequence).collect::<Vec<_>>(), vec![2, 1]);
    m.agent_store_insert(&input(3, NOW + 1), NOW + 1, policy).unwrap();
    assert_eq!(rows(&m).iter().map(|r| r.pointer.sequence).collect::<Vec<_>>(), vec![3, 2]);
}

#[test]
fn agent_store_ids_are_not_reused_after_pruning_to_empty_or_clear() {
    let m = Memory::open_in_memory().unwrap();
    let policy = AgentDigestPolicy { max_rows: 2, retention_ms: 1 };
    m.agent_store_insert(&input(0, NOW - 10), NOW, policy).unwrap();
    assert!(rows(&m).is_empty());
    m.agent_store_insert(&input(1, NOW), NOW, policy).unwrap();
    assert_eq!(rows(&m)[0].id, 2, "pruning must not reset the durable row ID sequence");
    m.clear().unwrap();
    m.agent_store_insert(&input(2, NOW), NOW, policy).unwrap();
    assert_eq!(rows(&m)[0].id, 3);
}

#[test]
fn agent_store_rejection_does_not_apply_a_new_retention_window() {
    let m = Memory::open_in_memory().unwrap();
    insert(&m, &input(0, NOW));
    let before = rows(&m);
    let mut bad = input(1, NOW + 100);
    bad.pointer.actor_id = Some(SECRET.into());
    let policy = AgentDigestPolicy { max_rows: 1, retention_ms: 1 };
    assert_eq!(m.agent_store_insert(&bad, NOW + 100, policy), Err(INVALID_INPUT.into()));
    assert_eq!(rows(&m), before, "validate before pruning even when all old rows would expire");
    insert(&m, &input(1, NOW));
    assert_eq!(rows(&m)[0].id, before[0].id + 1);
}

#[test]
fn agent_store_duplicate_stream_sequence_is_first_write_wins_without_new_id() {
    let m = Memory::open_in_memory().unwrap();
    let i = input(0, NOW);
    insert(&m, &i);
    let before = rows(&m);
    let mut replay = i.clone();
    replay.record.command = Some("do not overwrite".into());
    replay.record.exit_code = Some(42);
    replay.record.call_id = Some("replayed-call".into());
    replay.pointer.call_id = replay.record.call_id.clone();
    insert(&m, &replay);
    assert_eq!(rows(&m), before);
    insert(&m, &input(1, NOW));
    assert_eq!(rows(&m)[0].id, before[0].id + 1);
    assert_eq!(rows(&m).len(), 2);
    // Actor and source are stream identity, not a global sequence namespace.
    let mut other = i.clone();
    other.pointer.actor_id = Some("actor-b".into());
    insert(&m, &other);
    other.pointer.source = Source::Codex;
    other.record.source = Source::Codex;
    insert(&m, &other);
    assert_eq!(rows(&m).len(), 4);
    other.pointer.session_id = "session-b".into();
    other.record.session_id = "session-b".into();
    insert(&m, &other);
    assert_eq!(rows(&m).len(), 5);
}

fn rejected_unchanged(bad: AgentDigestInput, now: u64, policy: AgentDigestPolicy) {
    let m = Memory::open_in_memory().unwrap();
    insert(&m, &input(0, NOW));
    let before = rows(&m);
    assert_eq!(m.agent_store_insert(&bad, now, policy), Err(INVALID_INPUT.into()));
    assert_eq!(rows(&m), before, "rejection must not prune or change existing rows");
    insert(&m, &input(1, NOW));
    let after = rows(&m);
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].id, before[0].id + 1, "no ID/cursor gap on rejection");
}

#[test]
fn agent_store_invalid_identity_or_secret_pointer_never_changes_data_or_ids() {
    let good = input(1, NOW);
    let mut cases = vec![];
    for value in ["", " ", ".", "..", "bad\nidentity", "C:/private/session.jsonl", "C:private", "..\\private", SECRET] {
        let mut i = good.clone();
        i.pointer.session_id = value.into(); i.record.session_id = value.into(); cases.push(i);
        let mut i = good.clone(); i.pointer.actor_id = Some(value.into()); cases.push(i);
        let mut i = good.clone();
        i.pointer.call_id = Some(value.into()); i.record.call_id = Some(value.into()); cases.push(i);
    }
    let mut i = good.clone(); i.record.session_id = "different".into(); cases.push(i);
    let mut i = good.clone(); i.record.call_id = None; cases.push(i);
    let mut i = good.clone(); i.record.source = Source::Codex; cases.push(i);
    let mut i = good; i.record.source = Source::Unknown; i.pointer.source = Source::Unknown; cases.push(i);
    for i in cases { rejected_unchanged(i, NOW, AgentDigestPolicy::default()); }
}

#[test]
fn agent_store_invalid_policy_sequence_and_timestamp_are_atomic() {
    let defaults = AgentDigestPolicy::default();
    for policy in [
        AgentDigestPolicy { max_rows: 0, ..defaults },
        AgentDigestPolicy { max_rows: u64::MAX, ..defaults },
        AgentDigestPolicy { retention_ms: 0, ..defaults },
        AgentDigestPolicy { retention_ms: u64::MAX, ..defaults },
    ] { rejected_unchanged(input(1, NOW), NOW, policy); }
    let mut i = input(1, NOW); i.pointer.sequence = i64::MAX as u64 + 1;
    rejected_unchanged(i, NOW, defaults);
    for timestamp in [0, NOW + 1, i64::MAX as u64 + 1, u64::MAX] {
        rejected_unchanged(input(1, timestamp), NOW, defaults);
    }
    for now in [0, i64::MAX as u64 + 1, u64::MAX] {
        rejected_unchanged(input(1, NOW), now, defaults);
    }
}

#[test]
fn agent_store_valid_numeric_boundaries_and_early_retention_do_not_wrap() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_store_insert(&input(0, 1), 1, AgentDigestPolicy::default()).unwrap();
    assert_eq!(rows(&m)[0].timestamp_ms, 1);
    let max = i64::MAX as u64;
    let i = input(max, max);
    let policy = AgentDigestPolicy { max_rows: max, retention_ms: max };
    m.agent_store_insert(&i, max, policy).unwrap();
    let r = rows(&m).remove(0);
    assert_eq!(r.timestamp_ms, max);
    assert_eq!(r.pointer.sequence, max);
    assert_eq!(rows(&m).len(), 2);
}

#[test]
fn agent_store_unknown_exit_is_none_and_signed_extremes_are_exact() {
    let m = Memory::open_in_memory().unwrap();
    for (seq, exit) in [None, Some(-9), Some(0), Some(i64::MIN), Some(i64::MAX)].into_iter().enumerate() {
        let mut i = input(seq as u64, NOW);
        i.record.exit_code = exit;
        insert(&m, &i);
        let r = rows(&m).remove(0);
        assert_eq!(r.exit_code, exit);
        let label = exit.map(|v| v.to_string()).unwrap_or_else(|| "unknown".into());
        assert_eq!(r.summary, format!("Tool evidence: exit {label}; errors 1; traces 1; files 1"));
    }
    let mut terminal = input(5, NOW);
    terminal.pointer.source = Source::Terminal; terminal.record.source = Source::Terminal;
    terminal.pointer.actor_id = None; terminal.pointer.call_id = None;
    terminal.record.call_id = None; terminal.record.command = None; terminal.record.exit_code = None;
    terminal.record.confidence = Confidence::TerminalPattern;
    insert(&m, &terminal);
    let r = rows(&m).remove(0);
    assert_eq!((r.command_head, r.exit_code, r.confidence), (None, None, Confidence::TerminalPattern));
}

#[test]
fn agent_store_clear_removes_derived_and_old_memory_but_keeps_audit_settings_roots() {
    let m = Memory::open_in_memory().unwrap();
    let settings = AutonomySettings { enabled: true, investigate: true, ..Default::default() };
    let engine = EngineSettings { engine: "agy".into(), fallback: false };
    m.set_settings(&settings, 10).unwrap();
    m.set_engine_settings(&engine, 11).unwrap();
    m.aether_add_root("C:/w/project", 12).unwrap();
    m.aether_add_turn("user", "synthetic conversation", 13).unwrap();
    let mut e = AgentEvent::new(Agent::Claude, "metadata-session", 14, Kind::TurnEnd);
    e.project = Some("C:/w/project".into());
    m.observe(&e);
    let session = m.session("metadata-session").unwrap();
    let project = m.project("C:/w/project").unwrap();
    insert(&m, &input(0, NOW));
    assert_eq!(m.session("metadata-session"), Some(session));
    assert_eq!(m.project("C:/w/project"), Some(project));
    assert_eq!(rows(&m).len(), 1);
    let audit = m.audit_list(100);
    assert_eq!(audit.len(), 3);
    m.clear().unwrap();
    assert!(rows(&m).is_empty());
    assert!(m.session("metadata-session").is_none());
    assert!(m.top_projects(100).is_empty());
    assert!(m.aether_turns(100).is_empty());
    assert_eq!(m.audit_list(100), audit);
    assert_eq!(m.settings(), settings);
    assert_eq!(m.engine_settings(), engine);
    assert_eq!(m.aether_roots(), vec!["C:/w/project"]);
    // Clear must reset the live accumulator too (old clear semantics).
    e.ts = 15;
    m.observe(&e);
    assert_eq!(m.session("metadata-session").unwrap().turn_count, 1);
    assert_eq!(m.project("C:/w/project").unwrap().summary.split(';').next(), Some("1 sessions recorded, 1 turns"));
}
