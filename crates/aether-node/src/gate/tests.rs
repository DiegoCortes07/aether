use super::*;
use crate::MAX_REQUEST_BYTES;
use std::cell::Cell;
use std::io::Cursor;

const FULL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct NeverRead;
impl std::io::Read for NeverRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> { panic!("input read before command validation") }
}

fn envelope(registry: &str, request: &str) -> Vec<u8> {
    serde_json::json!({"gate":1,"registry":registry,"rid":7,"request":request}).to_string().into_bytes()
}

fn inner(rid: u64, v: u8) -> String {
    serde_json::json!({"op":"hello","v":v,"rid":rid}).to_string()
}

fn args(role: &str, registry: &str) -> Vec<String> {
    vec!["gate".into(), "--client".into(), registry.into(), "--role".into(), role.into()]
}

#[test]
fn valid_build_gate_routes_the_original_inner_bytes_once() {
    let body = inner(7, 1);
    let bytes = envelope(FULL, &body);
    let called = Cell::new(0);
    let mut output = Vec::new();
    let code = cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
        |role, raw, out| {
            called.set(called.get() + 1);
            assert_eq!(role, Role::Build);
            assert_eq!(raw, body.as_bytes());
            out.write_all(b"routed\n").unwrap();
            0
        });
    assert_eq!(code, 0);
    assert_eq!(called.get(), 1);
    assert_eq!(output, b"routed\n");
}

#[test]
fn valid_agent_gate_routes_only_after_registry_match() {
    let bytes = envelope(FULL, &inner(7, 1));
    let called = Cell::new(false);
    let mut output = Vec::new();
    assert_eq!(cli_with(&args("agent", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
        |role, _, _| { called.set(role == Role::Agent); 0 }), 0);
    assert!(called.get());
}

#[test]
fn mismatched_registry_returns_existing_denied_envelope_without_dispatch() {
    let bytes = envelope(OTHER, &inner(7, 1));
    let called = Cell::new(false);
    let mut output = Vec::new();
    assert_eq!(cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
        |_, _, _| { called.set(true); 0 }), 0);
    assert!(!called.get());
    let reply: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(reply, serde_json::json!({"rid":7,"ok":false,"error":{"code":"denied","reason":"other_registry"}}));
}

#[test]
fn bad_ssh_command_or_cli_shape_is_rejected_before_read_or_dispatch() {
    for (command, original) in [
        (args("build", FULL), Some("/usr/local/bin/aether-node serve --extra")),
        (args("build", "abc"), Some("/usr/local/bin/aether-node serve")),
        (args("other", FULL), Some("/usr/local/bin/aether-node serve")),
        (vec!["gate".into(), "--role".into(), "build".into()], Some("/usr/local/bin/aether-node serve")),
    ] {
        let mut output = Vec::new();
        let code = cli_with(&command, original, NeverRead, &mut output, |_, _, _| panic!("invalid gate dispatched"));
        assert_eq!(code, 2);
        assert!(output.is_empty());
    }
}

#[test]
fn malformed_duplicate_unknown_oversized_and_mismatched_inner_envelopes_never_dispatch() {
    let good = inner(7, 1);
    let cases = [
        b"{\"gate\":1,\"gate\":1,\"registry\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"rid\":7,\"request\":\"{\\\"op\\\":\\\"hello\\\",\\\"v\\\":1,\\\"rid\\\":7}\"}".to_vec(),
        serde_json::json!({"gate":1,"registry":FULL,"rid":7,"request":good,"extra":true}).to_string().into_bytes(),
        serde_json::json!([1,FULL,7,good]).to_string().into_bytes(),
        envelope(FULL, &inner(8, 1)),
        envelope(FULL, &inner(7, 2)),
        envelope(FULL, "{\"op\":\"hello\",\"v\":1,\"v\":1,\"rid\":7}"),
        b"not-json".to_vec(),
        vec![b' '; MAX_REQUEST_BYTES + 1],
    ];
    for bytes in cases {
        let called = Cell::new(false);
        let mut output = Vec::new();
        let code = cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
            |_, _, _| { called.set(true); 0 });
        assert_eq!(code, 2);
        assert!(!called.get());
        assert!(output.is_empty());
    }
}

#[test]
fn registry_must_be_exactly_lowercase_hex_and_role_exact() {
    for value in ["A".repeat(64), "g".repeat(64), "a".repeat(63), "a".repeat(65)] {
        assert!(parse_command(&args("build", &value)).is_none());
    }
    assert!(parse_command(&args("Build", FULL)).is_none());
    assert!(parse_command(&args("agent", FULL)).is_some());
}

#[test]
fn mismatched_inner_rid_and_non_v1_are_rejected_even_for_other_registry() {
    for body in [inner(8, 1), inner(7, 2)] {
        let mut output = Vec::new();
        let code = cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(envelope(OTHER, &body)), &mut output,
            |_, _, _| panic!("mismatched inner request dispatched"));
        assert_eq!(code, 2);
        assert!(output.is_empty());
    }
}

#[test]
fn valid_gate_requires_exact_command_and_envelope_size_counts_wrapper() {
    assert!(parse_command(&args("build", FULL)).is_some());
    let bytes = envelope(FULL, &inner(7, 1));
    assert!(bytes.len() <= MAX_REQUEST_BYTES);
    assert_eq!(cli_with(&args("build", FULL), None, Cursor::new(bytes), Vec::new(), |_, _, _| panic!("missing SSH command dispatched")), 2);
}

#[test]
fn legacy_serve_entries_are_local_only() {
    assert!(legacy_serve_allowed(false, false));
    assert!(!legacy_serve_allowed(false, true)); // SSH with no original command
    assert!(!legacy_serve_allowed(true, false));
    assert!(!legacy_serve_allowed(true, true));
}
