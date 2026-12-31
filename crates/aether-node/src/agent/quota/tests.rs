use super::*;
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn line(value: serde_json::Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&value).unwrap();
    bytes.push(b'\n');
    bytes
}

fn dir() -> PathBuf {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("aether-quota-{}-{nonce}", std::process::id()));
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn write_log(path: &Path, bytes: &[u8], mode: u32) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn only_final_typed_provider_error_can_classify_quota() {
    for code in ["quota_exceeded", "rate_limit_exceeded", "usage_limit_reached", "insufficient_quota"] {
        assert!(final_quota_event(&line(json!({"type":"turn.failed","error":{"code":code}}))));
    }

    let message = line(json!({"type":"error","message":"Usage limit reached: retry later"}));
    assert!(final_quota_event(&message));

    let mut stale = line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}}));
    stale.extend(line(json!({"type":"turn.completed","status":"completed"})));
    assert!(!final_quota_event(&stale));

    let mut stale_then_error = line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}}));
    stale_then_error.extend(line(json!({"type":"error","message":"network unavailable"})));
    assert!(!final_quota_event(&stale_then_error));

    assert!(!final_quota_event(br#"{"error":{"code":"quota_exceeded"}}"#));
    assert!(!final_quota_event(br#"{"type":"error","code":42,"message":"Usage limit reached"}"#));
    assert!(!final_quota_event(br#"{"type":"error","code":"server_error","error":{"code":"quota_exceeded"}}"#));
    assert!(!final_quota_event(br#"{"type":"tool_result","text":"quota_exceeded"}"#));
    assert!(!final_quota_event(br#"{"type":"assistant","message":{"text":"Usage limit reached"}}"#));
    assert!(!final_quota_event(br#"{"type":"error","code":"server_error","message":"Usage limit reached"}"#));
}

#[test]
fn final_event_must_be_complete_and_at_the_end_of_the_stream() {
    let mut complete_without_newline = line(json!({"type":"turn.failed","error":{"code":"rate_limit_exceeded"}}));
    complete_without_newline.pop();
    assert!(final_quota_event(&complete_without_newline));

    let mut truncated = line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}}));
    truncated.extend_from_slice(br#"{"type":"turn.failed","error":{"code":"quota_exceeded"}"#);
    assert!(!final_quota_event(&truncated));

    let mut earlier = line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}}));
    earlier.extend_from_slice(b"not-json");
    assert!(!final_quota_event(&earlier));
}

#[test]
fn final_tail_keeps_a_valid_five_mib_record_and_the_following_close() {
    let root = dir();
    let path = root.join("events.jsonl");
    let final_message = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"{}\"}}}}\n", "x".repeat(5 * 1024 * 1024));
    let close = line(json!({"type":"turn.completed"}));
    let mut bytes = final_message.into_bytes();
    bytes.extend_from_slice(&close);
    write_log(&path, &bytes, 0o600);
    let tail = final_tail(&path).unwrap();
    assert_eq!(tail.len(), bytes.len());
    assert!(tail.ends_with(&close));
    assert!(!final_quota_event(&tail));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn quota_log_read_is_private_single_link_and_uses_a_complete_tail_boundary() {
    let root = dir();
    let path = root.join("events.jsonl");
    write_log(&path, &line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}})), 0o600);
    assert!(is_quota_exit(Some(1), &path));
    assert!(!is_quota_exit(Some(0), &path));
    assert!(!is_quota_exit(None, &path));
    assert!(!is_quota_exit(Some(-1), &path));
    assert!(!is_quota_exit(Some(256), &path));

    let link = root.join("events-link.jsonl");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(!is_quota_exit(Some(1), &link));
    fs::remove_file(&link).unwrap();

    let hardlink = root.join("events-hardlink.jsonl");
    fs::hard_link(&path, &hardlink).unwrap();
    assert!(!is_quota_exit(Some(1), &path));
    fs::remove_file(&hardlink).unwrap();

    write_log(&path, &line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}})), 0o644);
    assert!(!is_quota_exit(Some(1), &path));

    let mut oversized_record = vec![b'x'; TAIL_BYTES + 128];
    oversized_record.push(b'\n');
    oversized_record.extend_from_slice(&line(json!({"type":"turn.failed","error":{"code":"quota_exceeded"}})));
    write_log(&path, &oversized_record, 0o600);
    assert!(is_quota_exit(Some(1), &path));

    // The bounded suffix itself starts with valid JSON, but is a fragment
    // unless its preceding byte is a record boundary.
    let mut spoofed_tail = b"x".to_vec();
    spoofed_tail.extend_from_slice(br#"{"type":"turn.failed","error":{"code":"quota_exceeded"}}"#);
    spoofed_tail.resize(TAIL_BYTES + 1, b' ');
    write_log(&path, &spoofed_tail, 0o600);
    assert!(!is_quota_exit(Some(1), &path));
    spoofed_tail[0] = b'\n';
    write_log(&path, &spoofed_tail, 0o600);
    assert!(is_quota_exit(Some(1), &path));

    fs::remove_dir_all(root).unwrap();
}
