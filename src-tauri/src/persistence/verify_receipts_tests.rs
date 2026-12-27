//! Synthetic receipts only. Every assertion goes through Memory's public interface, never SQL.
use super::verify_receipts::*;
use super::{Memory, DB_FILE};
use crate::assistant::norm;

const NOW: u64 = 4_000_000_000;
const HEX40: &str = "0123456789abcdef0123456789abcdef01234567";
const HEX64: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PROJ_KEY: &str = "sk-proj-SyntheticProjectKey0123456789";
const DEEPSEEK_VALUE: &str = "dsSyntheticValue0123456789abcdef";
const PEM_BODY: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSj";

fn input() -> ReceiptInput {
    ReceiptInput {
        session_id: "session-a".into(),
        agent: "claude".into(),
        project: "C:/work/app".into(),
        head: Some(HEX40.into()),
        fingerprint: "0123456789abcdef".into(),
        command: "cargo test".into(),
        verdict: "passed".into(),
        exit_code: Some(0),
        duration_ms: 1_234,
        test_count: Some(7),
        integrity: "tests_touched=0;inputs=1;outside=2;partial=false".into(),
        excerpt: "test result: ok. 7 passed".into(),
        source: ReceiptSource { kind: "verify_run".into(), reference: "run-1".into() },
    }
}
fn insert_at(m: &Memory, i: &ReceiptInput, now: u64) -> i64 {
    m.verify_receipt_insert(i, now, ReceiptPolicy::default()).unwrap()
}
fn all(m: &Memory) -> Vec<ReceiptRow> { m.verify_receipts(ReceiptFilter::default(), 200).unwrap() }
fn count(m: &Memory) -> u64 { m.verify_receipts_count().unwrap() }
fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-verify-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn contains_bytes(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}
/// Asserts a rejection is the fixed error and that stored rows and the row count are untouched.
fn assert_rejected(m: &Memory, bad: &ReceiptInput, why: &str) {
    let before = all(m);
    let before_count = count(m);
    let err = m.verify_receipt_insert(bad, NOW, ReceiptPolicy::default());
    assert_eq!(err, Err(INVALID_INPUT.to_string()), "{why}: must be rejected with the fixed error");
    assert_eq!(count(m), before_count, "{why}: row count changed");
    assert_eq!(all(m), before, "{why}: stored rows changed");
}

// ---- Rule 1: closed verdict set ----------------------------------------------------------------

#[test]
fn receipt_every_known_verdict_is_accepted_and_stored_verbatim() {
    let m = Memory::open_in_memory().unwrap();
    for (n, v) in ["passed", "failed", "not_run", "unavailable", "timeout"].into_iter().enumerate() {
        let mut i = input();
        i.verdict = v.into();
        let id = insert_at(&m, &i, NOW + n as u64);
        assert_eq!(id, n as i64 + 1);
        assert_eq!(count(&m), n as u64 + 1);
        assert_eq!(all(&m)[0].verdict, v);
    }
    assert_eq!(VERDICTS, ["passed", "failed", "not_run", "unavailable", "timeout"]);
}

#[test]
fn receipt_unknown_verdict_is_rejected_without_storing_anything() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    for bad in ["", "Passed", "PASSED", "pass", "ok", "passed ", " passed", "passed;DROP", "failed\n", "skipped", "界"] {
        let mut i = input();
        i.verdict = bad.into();
        assert_rejected(&m, &i, &format!("verdict {bad:?}"));
    }
    assert_eq!(count(&m), 1);
}

#[test]
fn receipt_rejected_insert_does_not_prune_or_consume_an_id() {
    let m = Memory::open_in_memory().unwrap();
    let policy = ReceiptPolicy { max_rows: 3, max_age_ms: 1_000 };
    assert_eq!(m.verify_receipt_insert(&input(), NOW, policy), Ok(1));
    let mut bad = input();
    bad.verdict = "bogus".into();
    // A rejected call carries a far-future clock and a tiny window; it must not prune anything.
    assert_eq!(m.verify_receipt_insert(&bad, NOW + 10_000_000, policy), Err(INVALID_INPUT.to_string()));
    assert_eq!(count(&m), 1);
    assert_eq!(m.verify_receipt_insert(&input(), NOW + 1, policy), Ok(2));
}

// ---- Rule 2: field bounds ----------------------------------------------------------------------

#[test]
fn receipt_roundtrip_returns_id_and_the_exact_stored_row() {
    let m = Memory::open_in_memory().unwrap();
    let i = input();
    assert_eq!(insert_at(&m, &i, NOW), 1);
    let expected = ReceiptRow {
        id: 1, created_ms: NOW, session_id: "session-a".into(), agent: "claude".into(),
        project: norm("C:/work/app"), head: Some(HEX40.into()), fingerprint: i.fingerprint.clone(),
        command: "cargo test".into(), verdict: "passed".into(), exit_code: Some(0), duration_ms: 1_234,
        test_count: Some(7), integrity: i.integrity.clone(), excerpt: i.excerpt.clone(), source: i.source.clone(),
    };
    assert_eq!(all(&m), vec![expected.clone()]);
    assert_eq!(m.verify_receipt_last_for_project("C:/work/app").unwrap(), Some(expected));
    assert_eq!(count(&m), 1);
}

#[test]
fn receipt_identity_fields_are_bounded_to_256_chars_and_single_line() {
    let m = Memory::open_in_memory().unwrap();
    let mut ok = input();
    ok.session_id = "界".repeat(256);
    ok.agent = "a".repeat(256);
    ok.project = format!("C:/{}", "p".repeat(253));
    insert_at(&m, &ok, NOW);
    assert_eq!(count(&m), 1);
    assert_eq!(all(&m)[0].session_id, "界".repeat(256));
    assert_eq!(all(&m)[0].agent, "a".repeat(256));

    let mut bad = input();
    bad.session_id = "界".repeat(257);
    assert_rejected(&m, &bad, "session id over 256");
    let mut bad = input();
    bad.agent = "a".repeat(257);
    assert_rejected(&m, &bad, "agent over 256");
    let mut bad = input();
    bad.project = format!("C:/{}", "p".repeat(254));
    assert_rejected(&m, &bad, "project over 256");
    let mut bad = input();
    bad.session_id = String::new();
    assert_rejected(&m, &bad, "empty session id");
    let mut bad = input();
    bad.session_id = "sess\nion".into();
    assert_rejected(&m, &bad, "control character in session id");
    let mut bad = input();
    bad.agent = "cla\tude".into();
    assert_rejected(&m, &bad, "control character in agent");
}

#[test]
fn receipt_fingerprint_is_lowercase_hex_and_bounded_to_128_chars() {
    let m = Memory::open_in_memory().unwrap();
    let mut ok = input();
    ok.fingerprint = "a".repeat(128);
    insert_at(&m, &ok, NOW);
    assert_eq!(all(&m)[0].fingerprint, "a".repeat(128));
    let mut ok = input();
    ok.fingerprint = "0123abcdef9".into();
    insert_at(&m, &ok, NOW + 1);
    assert_eq!(count(&m), 2);

    for bad in ["a".repeat(129), "0123abcdEF9".into(), "AKIAIOSFODNN7EXAMPLE".into(), "ghijklmn".into(), "abc-def".into(), "abc def".into(), "abc/def".into(), "abc\ndef".into(), "abcé".into(), "abc=".into()] {
        let mut i = input();
        i.fingerprint = bad.clone();
        assert_rejected(&m, &i, &format!("fingerprint {bad:?}"));
    }
}

#[test]
fn receipt_head_is_none_or_a_lowercase_hex_commit_id() {
    let m = Memory::open_in_memory().unwrap();
    let mut none = input();
    none.head = None;
    insert_at(&m, &none, NOW);
    assert_eq!(all(&m)[0].head, None);
    for (n, ok) in [HEX40, HEX64].into_iter().enumerate() {
        let mut i = input();
        i.head = Some(ok.into());
        insert_at(&m, &i, NOW + 1 + n as u64);
        assert_eq!(all(&m)[0].head.as_deref(), Some(ok));
    }
    assert_eq!(count(&m), 3);
    let upper = HEX40.to_uppercase();
    let not_hex = format!("{}g", &HEX40[..39]);
    let too_long = format!("{HEX64}0");
    let too_long40 = format!("{HEX40}0");
    for bad in ["", &HEX40[..39], too_long40.as_str(), &HEX64[..63], too_long.as_str(), upper.as_str(), not_hex.as_str(), "HEAD"] {
        let mut i = input();
        i.head = Some(bad.to_owned());
        assert_rejected(&m, &i, &format!("head {bad:?}"));
    }
}

#[test]
fn receipt_text_fields_are_capped_at_exactly_their_limits_with_an_ellipsis() {
    assert_eq!((COMMAND_CHARS, EXCERPT_CHARS, INTEGRITY_CHARS, IDENTITY_CHARS, FINGERPRINT_CHARS), (120, 300, 400, 256, 128));
    let m = Memory::open_in_memory().unwrap();
    for (n, (limit, field)) in [(120usize, 0), (300, 1), (400, 2)].into_iter().enumerate() {
        for (k, len) in [limit - 1, limit, limit + 1].into_iter().enumerate() {
            let mut i = input();
            let text = "界".repeat(len);
            match field { 0 => i.command = text, 1 => i.excerpt = text, _ => i.integrity = text }
            insert_at(&m, &i, NOW + (n * 10 + k) as u64);
            let r = all(&m).remove(0);
            let stored = match field { 0 => r.command, 1 => r.excerpt, _ => r.integrity };
            let expected = if len <= limit { "界".repeat(len) } else { format!("{}…", "界".repeat(limit - 1)) };
            assert_eq!(stored, expected, "field {field} len {len}");
            assert_eq!(stored.chars().count(), len.min(limit));
        }
    }
}

#[test]
fn receipt_control_characters_are_flattened_to_single_spaces_like_the_digest_store() {
    let m = Memory::open_in_memory().unwrap();
    let mut i = input();
    i.command = "cargo\n test\t--quiet\u{7}".into();
    i.excerpt = "error:\n bad\r\n input\u{1b}[0m".into();
    i.integrity = "tests_touched=0;\ninputs=1\u{0}".into();
    insert_at(&m, &i, NOW);
    let r = all(&m).remove(0);
    assert_eq!(r.command, "cargo test --quiet");
    assert_eq!(r.excerpt, "error: bad input [0m");
    assert_eq!(r.integrity, "tests_touched=0; inputs=1");
    for s in [&r.command, &r.excerpt, &r.integrity] {
        assert!(!s.chars().any(|c| c.is_control()));
    }
}

#[test]
fn receipt_redacts_complete_values_before_every_cap() {
    let m = Memory::open_in_memory().unwrap();
    let secret = "sk-syntheticCredential987654321";
    let mut i = input();
    // The key starts before, and finishes after, each cap: cutting first would leave a private prefix.
    i.command = format!("{} {secret}", "界".repeat(114));
    i.excerpt = format!("{} {secret}", "界".repeat(294));
    i.integrity = format!("{} {secret}", "界".repeat(394));
    insert_at(&m, &i, NOW);
    let r = all(&m).remove(0);
    assert_eq!(r.command, format!("{} [red…", "界".repeat(114)));
    assert_eq!(r.excerpt, format!("{} [red…", "界".repeat(294)));
    assert_eq!(r.integrity, format!("{} [red…", "界".repeat(394)));
    assert_eq!(r.command.chars().count(), COMMAND_CHARS);
    assert_eq!(r.excerpt.chars().count(), EXCERPT_CHARS);
    assert_eq!(r.integrity.chars().count(), INTEGRITY_CHARS);
    assert!(!format!("{r:?}").contains("sk-s"));
}

// ---- Rule 3: redaction -------------------------------------------------------------------------

/// (planted text, fragment that must never be stored)
fn planted() -> Vec<(String, &'static str)> {
    vec![
        (format!("run {PROJ_KEY} now"), PROJ_KEY),
        (format!("run DEEPSEEK_API_KEY={DEEPSEEK_VALUE} now"), DEEPSEEK_VALUE),
        (format!("-----BEGIN PRIVATE KEY-----\n{PEM_BODY}\n-----END PRIVATE KEY-----"), PEM_BODY),
    ]
}

#[test]
fn receipt_planted_keys_never_reach_command_excerpt_or_integrity() {
    for (text, needle) in planted() {
        for field in 0..3 {
            let m = Memory::open_in_memory().unwrap();
            let mut i = input();
            match field { 0 => i.command = text.clone(), 1 => i.excerpt = text.clone(), _ => i.integrity = text.clone() }
            insert_at(&m, &i, NOW);
            assert_eq!(count(&m), 1);
            let visible = format!("{:?}", all(&m)).to_lowercase();
            assert!(!visible.contains(&needle.to_lowercase()), "field {field} leaked {needle}");
            assert!(visible.contains("redacted") || visible.contains("[red"), "field {field} shows no mask");
            let last = format!("{:?}", m.verify_receipt_last_for_project("C:/work/app").unwrap()).to_lowercase();
            assert!(!last.contains(&needle.to_lowercase()));
        }
    }
}

#[test]
fn receipt_planted_key_in_project_path_is_masked_and_still_queryable_by_the_same_path() {
    for needle in [PROJ_KEY, DEEPSEEK_VALUE] {
        let m = Memory::open_in_memory().unwrap();
        let planted = if needle == PROJ_KEY { format!("C:/work/{PROJ_KEY}/app") } else { format!("C:/work/DEEPSEEK_API_KEY={DEEPSEEK_VALUE}/app") };
        let mut i = input();
        i.project = planted.clone();
        insert_at(&m, &i, NOW);
        assert_eq!(count(&m), 1);
        let visible = format!("{:?}", all(&m)).to_lowercase();
        assert!(!visible.contains(&needle.to_lowercase()), "project leaked {needle}");
        assert!(all(&m)[0].project.contains("[redacted]"));
        // Filtering by the planted path must not echo it and must match the masked row.
        let hit = m.verify_receipts(ReceiptFilter { session_id: None, project: Some(&planted) }, 10).unwrap();
        assert_eq!(hit.len(), 1);
        assert!(!format!("{hit:?}").to_lowercase().contains(&needle.to_lowercase()));
    }
}

#[test]
fn receipt_secret_shaped_session_id_or_agent_is_rejected_not_stored() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    for secret in [PROJ_KEY, "sk-syntheticCredential987654321", "DEEPSEEK_API_KEY=dsSyntheticValue0123456789abcdef"] {
        let mut bad = input();
        bad.session_id = secret.into();
        assert_rejected(&m, &bad, "secret-shaped session id");
        let mut bad = input();
        bad.agent = secret.into();
        assert_rejected(&m, &bad, "secret-shaped agent");
    }
}

#[test]
fn receipt_database_file_bytes_hold_no_trace_of_a_planted_key() {
    let dir = scratch("bytes");
    let path = dir.join(DB_FILE);
    let needles = [PROJ_KEY, DEEPSEEK_VALUE, PEM_BODY, "sk-proj-"];
    let scan = |stage: &str| {
        let bytes = std::fs::read(&path).unwrap();
        for n in needles {
            assert!(!contains_bytes(&bytes, n), "{stage}: database file still contains {n}");
        }
    };
    {
        let m = Memory::open(&path).unwrap();
        let mut i = input();
        i.command = format!("cargo test --token {PROJ_KEY}");
        i.excerpt = format!("failed DEEPSEEK_API_KEY={DEEPSEEK_VALUE}\n-----BEGIN PRIVATE KEY-----\n{PEM_BODY}\n-----END PRIVATE KEY-----");
        i.integrity = format!("tests_touched=0;note={PROJ_KEY}");
        i.project = format!("C:/work/{PROJ_KEY}/app");
        insert_at(&m, &i, NOW);
        assert_eq!(count(&m), 1, "the receipt must be stored for the scan to mean anything");
        scan("after insert, store open");
        // A second pass after a clean receipt proves the scan is not trivially satisfied by an empty file.
        let ok = input();
        insert_at(&m, &ok, NOW + 1);
        assert_eq!(count(&m), 2);
        scan("after second insert, store open");
    }
    scan("after closing the store");
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(count(&m), 2);
        m.verify_receipts_clear().unwrap();
        assert_eq!(count(&m), 0);
    }
    scan("after clear");
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- Rule 4: cap and retention -----------------------------------------------------------------

#[test]
fn receipt_default_policy_is_two_thousand_rows_and_ninety_days() {
    let p = ReceiptPolicy::default();
    assert_eq!((p.max_rows, p.max_age_ms), (2_000, 90 * 24 * 60 * 60 * 1_000));
}

#[test]
fn receipt_cap_keeps_the_newest_rows_only() {
    let m = Memory::open_in_memory().unwrap();
    let policy = ReceiptPolicy { max_rows: 3, max_age_ms: u64::MAX / 2 };
    let mut ids = vec![];
    for n in 0..5u64 {
        let mut i = input();
        i.command = format!("run-{n}");
        ids.push(m.verify_receipt_insert(&i, NOW + n, policy).unwrap());
        assert_eq!(count(&m), (n + 1).min(3));
    }
    assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    let rows = all(&m);
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![5, 4, 3]);
    assert_eq!(rows.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), vec!["run-4", "run-3", "run-2"]);
}

#[test]
fn receipt_rows_older_than_max_age_are_pruned_and_the_exact_boundary_is_kept() {
    let m = Memory::open_in_memory().unwrap();
    let policy = ReceiptPolicy { max_rows: 100, max_age_ms: 1_000 };
    let t = NOW;
    let mut a = input();
    a.command = "oldest".into();
    m.verify_receipt_insert(&a, t, policy).unwrap();
    let mut b = input();
    b.command = "boundary".into();
    // Exactly max_age after `oldest`: age == max_age, kept.
    m.verify_receipt_insert(&b, t + 1_000, policy).unwrap();
    assert_eq!(all(&m).iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), vec!["boundary", "oldest"]);
    // One millisecond later `oldest` is strictly older than the window and goes; `boundary` is 1_000 old and stays.
    let mut c = input();
    c.command = "newest".into();
    m.verify_receipt_insert(&c, t + 1_001, policy).unwrap();
    assert_eq!(all(&m).iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), vec!["newest", "boundary"]);
    assert_eq!(count(&m), 2);
    // A big jump prunes everything except the row just written.
    let mut d = input();
    d.command = "late".into();
    m.verify_receipt_insert(&d, t + 100_000, policy).unwrap();
    assert_eq!(all(&m).iter().map(|r| r.command.as_str()).collect::<Vec<_>>(), vec!["late"]);
}

// ---- Rule 5: queries ---------------------------------------------------------------------------

fn seeded() -> Memory {
    let m = Memory::open_in_memory().unwrap();
    for (n, (session, project)) in [("s1", "C:/work/app"), ("s2", "C:/work/other"), ("s1", "C:/work/other"), ("s2", "C:/work/app")].into_iter().enumerate() {
        let mut i = input();
        i.session_id = session.into();
        i.project = project.into();
        i.command = format!("run-{n}");
        insert_at(&m, &i, NOW + n as u64);
    }
    m
}
fn commands(rows: &[ReceiptRow]) -> Vec<&str> { rows.iter().map(|r| r.command.as_str()).collect() }

#[test]
fn receipt_query_is_newest_first_and_filters_by_session_and_project() {
    let m = seeded();
    assert_eq!(commands(&all(&m)), vec!["run-3", "run-2", "run-1", "run-0"]);
    let by_session = m.verify_receipts(ReceiptFilter { session_id: Some("s1"), project: None }, 10).unwrap();
    assert_eq!(commands(&by_session), vec!["run-2", "run-0"]);
    let by_project = m.verify_receipts(ReceiptFilter { session_id: None, project: Some("C:/work/other") }, 10).unwrap();
    assert_eq!(commands(&by_project), vec!["run-2", "run-1"]);
    let both = m.verify_receipts(ReceiptFilter { session_id: Some("s2"), project: Some("C:/work/app") }, 10).unwrap();
    assert_eq!(commands(&both), vec!["run-3"]);
    let none = m.verify_receipts(ReceiptFilter { session_id: Some("s3"), project: None }, 10).unwrap();
    assert!(none.is_empty(), "a filter that matches nothing must not widen to everything");
    let none = m.verify_receipts(ReceiptFilter { session_id: Some("s1"), project: Some("C:/work/nowhere") }, 10).unwrap();
    assert!(none.is_empty());
    assert_eq!(count(&m), 4);
}

#[test]
fn receipt_project_filter_compares_after_normalization() {
    let m = seeded();
    for spelling in ["C:\\work\\app", "C:/work/app/", "C:\\work\\app\\", "C:/work/app"] {
        let hit = m.verify_receipts(ReceiptFilter { session_id: None, project: Some(spelling) }, 10).unwrap();
        assert_eq!(commands(&hit), vec!["run-3", "run-0"], "spelling {spelling:?}");
        assert!(hit.iter().all(|r| r.project == norm("C:/work/app")));
        assert_eq!(m.verify_receipt_last_for_project(spelling).unwrap().map(|r| r.command), Some("run-3".into()));
    }
    let mut i = input();
    i.project = "C:\\Work\\Mixed\\".into();
    insert_at(&m, &i, NOW + 10);
    assert_eq!(all(&m)[0].project, norm("C:\\Work\\Mixed\\"));
    assert_eq!(m.verify_receipts(ReceiptFilter { session_id: None, project: Some("C:/Work/Mixed") }, 10).unwrap().len(), 1);
}

#[test]
fn receipt_query_limit_is_clamped_to_one_through_two_hundred() {
    let m = Memory::open_in_memory().unwrap();
    for n in 0..205u64 {
        let mut i = input();
        i.command = format!("run-{n}");
        insert_at(&m, &i, NOW + n);
    }
    assert_eq!(count(&m), 205);
    let one = m.verify_receipts(ReceiptFilter::default(), 0).unwrap();
    assert_eq!(commands(&one), vec!["run-204"]);
    assert_eq!(m.verify_receipts(ReceiptFilter::default(), 1).unwrap().len(), 1);
    assert_eq!(m.verify_receipts(ReceiptFilter::default(), 5).unwrap().len(), 5);
    let max = m.verify_receipts(ReceiptFilter::default(), 10_000).unwrap();
    assert_eq!(max.len(), 200);
    assert_eq!(max[0].command, "run-204");
    assert_eq!(max[199].command, "run-5");
    assert_eq!(MAX_QUERY_ROWS, 200);
}

#[test]
fn receipt_equal_timestamps_are_ordered_by_row_id_newest_first() {
    let m = Memory::open_in_memory().unwrap();
    for n in 0..3 {
        let mut i = input();
        i.command = format!("run-{n}");
        insert_at(&m, &i, NOW);
    }
    assert_eq!(commands(&all(&m)), vec!["run-2", "run-1", "run-0"]);
    assert_eq!(m.verify_receipt_last_for_project("C:/work/app").unwrap().unwrap().command, "run-2");
}

#[test]
fn receipt_last_for_project_returns_the_newest_or_none() {
    let m = seeded();
    assert_eq!(m.verify_receipt_last_for_project("C:/work/app").unwrap().unwrap().command, "run-3");
    assert_eq!(m.verify_receipt_last_for_project("C:/work/other").unwrap().unwrap().command, "run-2");
    assert_eq!(m.verify_receipt_last_for_project("C:/work/nowhere").unwrap(), None);
    assert_eq!(Memory::open_in_memory().unwrap().verify_receipt_last_for_project("C:/work/app").unwrap(), None);
}

// ---- Rule 6: numeric range ---------------------------------------------------------------------

#[test]
fn receipt_numbers_roundtrip_exactly_up_to_i64_max() {
    let m = Memory::open_in_memory().unwrap();
    let max = i64::MAX as u64;
    for (n, (dur, tests, exit)) in [(0u64, Some(0u64), Some(0i64)), (1, None, None), (max, Some(max), Some(i64::MIN)), (7, Some(1), Some(i64::MAX)), (99, Some(12_345), Some(-9))].into_iter().enumerate() {
        let mut i = input();
        i.duration_ms = dur;
        i.test_count = tests;
        i.exit_code = exit;
        insert_at(&m, &i, NOW + n as u64);
        let r = all(&m).remove(0);
        assert_eq!((r.duration_ms, r.test_count, r.exit_code), (dur, tests, exit));
    }
    assert_eq!(count(&m), 5);
}

#[test]
fn receipt_numbers_above_i64_max_are_rejected_not_saturated() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    for big in [i64::MAX as u64 + 1, u64::MAX] {
        let mut i = input();
        i.duration_ms = big;
        assert_rejected(&m, &i, &format!("duration {big}"));
        let mut i = input();
        i.test_count = Some(big);
        assert_rejected(&m, &i, &format!("test count {big}"));
    }
}

// ---- Rule 7: clearing --------------------------------------------------------------------------

#[test]
fn receipt_clear_empties_the_store_and_a_fresh_insert_works() {
    let m = seeded();
    assert_eq!(count(&m), 4);
    m.verify_receipts_clear().unwrap();
    assert_eq!(count(&m), 0);
    assert!(all(&m).is_empty());
    assert_eq!(m.verify_receipt_last_for_project("C:/work/app").unwrap(), None);
    m.verify_receipts_clear().unwrap();
    insert_at(&m, &input(), NOW);
    assert_eq!(count(&m), 1);
}

#[test]
fn clear_local_memory_also_empties_verify_receipts() {
    let m = seeded();
    assert_eq!(count(&m), 4, "seeded receipts must be stored before the wipe");
    m.clear().unwrap();
    assert_eq!(count(&m), 0);
    assert!(all(&m).is_empty());
    assert_eq!(m.verify_receipt_last_for_project("C:/work/app").unwrap(), None);
}

fn read_db_and_wal(path: &std::path::Path) -> Vec<u8> {
    let mut bytes = std::fs::read(path).unwrap_or_default();
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    if let Ok(wal_bytes) = std::fs::read(std::path::PathBuf::from(wal)) {
        bytes.extend_from_slice(&wal_bytes);
    }
    bytes
}

#[test]
fn clear_local_memory_leaves_no_receipt_bytes_in_the_database_file() {
    let dir = scratch("clear");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        let mut i = input();
        i.command = "marker-command-9f3a1c".into();
        insert_at(&m, &i, NOW);
        assert_eq!(count(&m), 1);
        assert!(
            contains_bytes(&read_db_and_wal(&path), "marker-command-9f3a1c"),
            "the row must reach the file first"
        );
        m.clear().unwrap();
    }
    assert!(!contains_bytes(
        &read_db_and_wal(&path),
        "marker-command-9f3a1c"
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

fn assert_clear_waits_for_wal_reader(
    tag: &str,
    seed: impl FnOnce(&Memory, &str),
    clear: impl Fn(&Memory, &str) -> Result<(), String>,
) {
    let dir = scratch(tag);
    let path = dir.join(DB_FILE);
    let marker = "marker-command-9f3a1c".to_owned();
    let memory = Memory::open(&path).unwrap();
    seed(&memory, &marker);
    assert!(
        contains_bytes(&read_db_and_wal(&path), &marker),
        "{tag}: the seeded row must reach the database files"
    );

    let reader = rusqlite::Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT COUNT(*) FROM sqlite_schema", [], |r| r.get(0))
        .unwrap();
    assert!(
        clear(&memory, &marker).is_err(),
        "privacy clear must not report success while WAL truncation is busy"
    );
    assert!(
        contains_bytes(&read_db_and_wal(&path), &marker),
        "the pinned reader keeps old WAL bytes until it releases its snapshot"
    );

    reader.execute_batch("ROLLBACK").unwrap();
    clear(&memory, &marker).unwrap();
    assert!(
        !contains_bytes(&read_db_and_wal(&path), &marker),
        "successful retry must erase the marker from the database and WAL"
    );
}

#[test]
fn privacy_clears_report_busy_wal_and_retry_after_reader_release() {
    assert_clear_waits_for_wal_reader(
        "clear-all",
        |m, marker| {
            let mut i = input();
            i.command = marker.into();
            insert_at(m, &i, NOW);
        },
        |m, _| m.clear(),
    );
    assert_clear_waits_for_wal_reader(
        "clear-legacy",
        |m, marker| {
            m.aether_add_turn("user", marker, NOW).unwrap();
        },
        |m, _| m.aether_clear_turns(),
    );
    assert_clear_waits_for_wal_reader(
        "clear-conversation",
        |m, marker| {
            m.conversation_add_turn(marker, "user", "synthetic", NOW)
                .unwrap();
        },
        |m, marker| m.conversation_clear_turns(marker),
    );
    assert_clear_waits_for_wal_reader(
        "clear-agent",
        |m, marker| {
            let mut i = input();
            i.session_id = "agent-clear".into();
            i.command = marker.into();
            insert_at(m, &i, NOW);
        },
        |m, _| m.delete_agent("agent-clear", NOW).map(|_| ()),
    );
    assert_clear_waits_for_wal_reader(
        "clear-receipts",
        |m, marker| {
            let mut i = input();
            i.command = marker.into();
            insert_at(m, &i, NOW);
        },
        |m, _| m.verify_receipts_clear(),
    );
}

// ---- Rule 8: idempotent schema -----------------------------------------------------------------

#[test]
fn receipt_reopening_an_existing_database_keeps_rows_and_does_not_error() {
    let dir = scratch("reopen");
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(insert_at(&m, &input(), NOW), 1);
    }
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(count(&m), 1);
        let mut i = input();
        i.command = "second".into();
        assert_eq!(insert_at(&m, &i, NOW + 1), 2);
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(commands(&all(&m)), vec!["second", "cargo test"]);
    assert_eq!(count(&m), 2);
    drop(m);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- Gaps found by mutation ---------------------------------------------------------------------

#[test]
fn receipt_project_and_source_must_be_present_single_line_and_bounded() {
    let m = Memory::open_in_memory().unwrap();
    let mut empty_project = input();
    empty_project.project = String::new();
    assert_rejected(&m, &empty_project, "empty project");
    let mut control_project = input();
    control_project.project = "C:/work\n/app".into();
    assert_rejected(&m, &control_project, "control character in project");
    let mut long_project = input();
    long_project.project = "p".repeat(IDENTITY_CHARS + 1);
    assert_rejected(&m, &long_project, "project over 256 characters");
    let mut edge_project = input();
    edge_project.project = "p".repeat(IDENTITY_CHARS);
    assert!(m.verify_receipt_insert(&edge_project, NOW, ReceiptPolicy::default()).is_ok(), "exactly 256 is accepted");
    for bad in ["", "kind\nline", &"k".repeat(IDENTITY_CHARS + 1), "sk-proj-SyntheticSourceKey0123456789"] {
        let mut kind = input();
        kind.source.kind = bad.chars().take(300).collect();
        assert_rejected(&m, &kind, &format!("source kind {bad:?}"));
        let mut reference = input();
        reference.source.reference = bad.chars().take(300).collect();
        assert_rejected(&m, &reference, &format!("source reference {bad:?}"));
    }
}

#[test]
fn receipt_empty_fingerprint_is_rejected() {
    let m = Memory::open_in_memory().unwrap();
    let mut bad = input();
    bad.fingerprint = String::new();
    assert_rejected(&m, &bad, "empty fingerprint");
}

#[test]
fn receipt_a_clock_or_policy_that_does_not_fit_the_database_is_rejected_and_stores_nothing() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    let before = all(&m);
    let too_big = i64::MAX as u64 + 1;
    for (why, now, policy) in [
        ("now above i64::MAX", too_big, ReceiptPolicy::default()),
        ("zero rows allowed", NOW, ReceiptPolicy { max_rows: 0, ..ReceiptPolicy::default() }),
        ("max_rows above i64::MAX", NOW, ReceiptPolicy { max_rows: too_big, ..ReceiptPolicy::default() }),
        ("max_age above i64::MAX", NOW, ReceiptPolicy { max_age_ms: too_big, ..ReceiptPolicy::default() }),
    ] {
        assert_eq!(m.verify_receipt_insert(&input(), now, policy), Err(INVALID_INPUT.to_string()), "{why}");
        assert_eq!(all(&m), before, "{why}: nothing stored, nothing pruned");
    }
}

#[test]
fn receipt_cap_among_equal_timestamps_keeps_the_highest_ids() {
    let m = Memory::open_in_memory().unwrap();
    let policy = ReceiptPolicy { max_rows: 2, ..ReceiptPolicy::default() };
    let ids: Vec<i64> = (0..3).map(|_| m.verify_receipt_insert(&input(), NOW, policy).unwrap()).collect();
    assert_eq!(all(&m).iter().map(|r| r.id).collect::<Vec<_>>(), vec![ids[2], ids[1]], "the oldest of the tie goes");
}

#[test]
fn receipt_filters_that_are_not_valid_ids_or_paths_are_rejected_not_answered_with_nothing() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    for bad in ["", "line\nbreak", &"s".repeat(IDENTITY_CHARS + 1)] {
        let by_session = m.verify_receipts(ReceiptFilter { session_id: Some(bad), project: None }, 10);
        assert_eq!(by_session, Err(INVALID_INPUT.to_string()), "session filter {bad:?}");
        let by_project = m.verify_receipts(ReceiptFilter { session_id: None, project: Some(bad) }, 10);
        assert_eq!(by_project, Err(INVALID_INPUT.to_string()), "project filter {bad:?}");
    }
}

#[test]
fn receipt_a_row_with_a_negative_number_in_the_file_fails_closed_instead_of_being_reinterpreted() {
    let m = Memory::open_in_memory().unwrap();
    insert_at(&m, &input(), NOW);
    m.conn.lock().unwrap().execute("UPDATE verify_receipts SET created_ms = -5", []).unwrap();
    assert!(m.verify_receipts(ReceiptFilter::default(), 10).is_err(), "created_ms");
    m.conn.lock().unwrap().execute("UPDATE verify_receipts SET created_ms = 5, duration_ms = -7", []).unwrap();
    assert!(m.verify_receipts(ReceiptFilter::default(), 10).is_err(), "duration_ms");
    m.conn.lock().unwrap().execute("UPDATE verify_receipts SET duration_ms = 7, test_count = -1", []).unwrap();
    assert!(m.verify_receipts(ReceiptFilter::default(), 10).is_err(), "test_count");
}

#[test]
fn receipt_dated_before_the_retention_window_of_a_full_table_is_refused_not_reported_as_stored() {
    let m = Memory::open_in_memory().unwrap();
    let policy = ReceiptPolicy { max_rows: 2, ..ReceiptPolicy::default() };
    m.verify_receipt_insert(&input(), NOW + 10, policy).unwrap();
    m.verify_receipt_insert(&input(), NOW + 20, policy).unwrap();
    let before = all(&m);
    assert_eq!(m.verify_receipt_insert(&input(), NOW, policy), Err(INVALID_INPUT.to_string()), "it would be pruned the moment it was stored");
    assert_eq!(all(&m), before, "and the table is as it was");
}

#[test]
fn receipt_clearing_only_the_receipts_leaves_no_trace_of_them_in_the_database_file() {
    let dir = scratch("clear-receipts-only");
    let path = dir.join(DB_FILE);
    let marker = "ReceiptMarkerProjectZq81";
    {
        let m = Memory::open(&path).unwrap();
        let mut i = input();
        i.project = format!("C:/work/{marker}");
        i.excerpt = "MarkerExcerptZq81 test result".into();
        insert_at(&m, &i, NOW);
        let file = read_db_and_wal(&path);
        assert!(contains_bytes(&file, marker) || contains_bytes(&file, &marker.to_lowercase()), "the marker is in the file before the clear");
        m.verify_receipts_clear().unwrap();
        assert_eq!(count(&m), 0);
    }
    let file = read_db_and_wal(&path);
    assert!(!contains_bytes(&file, marker) && !contains_bytes(&file, &marker.to_lowercase()) && !contains_bytes(&file, "MarkerExcerptZq81"), "no receipt bytes left");
    let _ = std::fs::remove_dir_all(dir);
}
