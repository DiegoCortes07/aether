use super::*;
use crate::MAX_REQUEST_BYTES;
use std::cell::Cell;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::os::unix::fs::PermissionsExt;

const FULL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct NeverRead;
impl std::io::Read for NeverRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> { panic!("input read before command validation") }
}

fn envelope(registry: &str, request: &str) -> Vec<u8> {
    serde_json::json!({"gate":2,"registry":registry,"rid":7,"request":request,"sent_ms":1000,"state_id":FULL}).to_string().into_bytes()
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
        |role, gate, op, raw, out| {
            called.set(called.get() + 1);
            assert_eq!(role, Role::Build);
            assert_eq!(gate.state_id.as_deref(), Some(FULL));
            assert_eq!(gate.sent_ms, 1000);
            assert_eq!(op, "hello");
            assert_eq!(raw, body.as_bytes());
            out.write_all(b"routed\n").unwrap();
            0
        });
    assert_eq!(code, 0);
    assert_eq!(called.get(), 1);
    assert_eq!(output, b"routed\n");
}

#[test]
fn reading_a_finished_run_does_not_need_a_clock_like_new_work_does() {
    for op in [
        "agent_answer", "agent_steps", "agent_result", "agent_snapshot", "agent_snapshot_recv",
        "agent_auth_poll", "agent_auth_cancel", "status", "log",
    ] {
        assert!(!new_work(op), "{op}");
    }
    for op in ["sources", "agent_start", "put", "agent_auth_status", "agent_auth_start", "agent_auth_input"] {
        assert!(new_work(op), "{op}");
    }
}

#[test]
fn only_a_gated_build_start_captures_a_permit_clock_origin() {
    assert!(capture_build_origin(Role::Build, "start", 1).unwrap().is_some());
    assert!(capture_build_origin(Role::Build, "status", 1).unwrap().is_none());
    assert!(capture_build_origin(Role::Agent, "start", 1).unwrap().is_none());
    assert!(capture_build_origin(Role::Build, "start", 0).is_err());
}

#[test]
fn valid_agent_gate_routes_only_after_registry_match() {
    let bytes = envelope(FULL, &inner(7, 1));
    let called = Cell::new(false);
    let mut output = Vec::new();
    assert_eq!(cli_with(&args("agent", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
        |role, _, _, _, _| { called.set(role == Role::Agent); 0 }), 0);
    assert!(called.get());
}

#[test]
fn mismatched_registry_returns_existing_denied_envelope_without_dispatch() {
    let bytes = envelope(OTHER, &inner(7, 1));
    let called = Cell::new(false);
    let mut output = Vec::new();
    assert_eq!(cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
        |_, _, _, _, _| { called.set(true); 0 }), 0);
    assert!(!called.get());
    let reply: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(reply, serde_json::json!({"rid":7,"ok":false,"error":{"code":"denied","reason":"other_registry"}}));
    let malformed_other = serde_json::json!({"gate":2,"registry":OTHER,"rid":7,"request":inner(7,1),"sent_ms":0,"state_id":"bad"}).to_string();
    let mut output = Vec::new();
    assert_eq!(cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(malformed_other), &mut output,
        |_, _, _, _, _| panic!("other registry dispatched")), 0);
    let reply: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(reply["error"]["reason"], "other_registry");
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
        let code = cli_with(&command, original, NeverRead, &mut output, |_, _, _, _, _| panic!("invalid gate dispatched"));
        assert_eq!(code, 2);
        assert!(output.is_empty());
    }
}

#[test]
fn malformed_duplicate_unknown_oversized_and_mismatched_inner_envelopes_never_dispatch() {
    let good = inner(7, 1);
    let cases = [
        b"{\"gate\":2,\"gate\":2,\"registry\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"rid\":7,\"request\":\"{\\\"op\\\":\\\"hello\\\",\\\"v\\\":1,\\\"rid\\\":7}\",\"sent_ms\":1000}".to_vec(),
        serde_json::json!({"gate":2,"registry":FULL,"rid":7,"request":good,"sent_ms":1000,"extra":true}).to_string().into_bytes(),
        serde_json::json!([2,FULL,7,good,1000]).to_string().into_bytes(),
        envelope(FULL, &inner(8, 1)),
        envelope(FULL, &inner(7, 2)),
        envelope(FULL, "{\"op\":\"hello\",\"v\":1,\"v\":1,\"rid\":7}"),
        envelope(FULL, "{\"op\":\"hello\",\"op\":\"start\",\"v\":1,\"rid\":7}"),
        serde_json::json!({"gate":2,"registry":FULL,"rid":7,"request":good,"sent_ms":0,"state_id":FULL}).to_string().into_bytes(),
        serde_json::json!({"gate":2,"registry":FULL,"rid":7,"request":good,"sent_ms":1000,"state_id":"../bad"}).to_string().into_bytes(),
        b"not-json".to_vec(),
        vec![b' '; MAX_REQUEST_BYTES + 1],
    ];
    for bytes in cases {
        let called = Cell::new(false);
        let mut output = Vec::new();
        let code = cli_with(&args("build", FULL), Some("/usr/local/bin/aether-node serve"), Cursor::new(bytes), &mut output,
            |_, _, _, _, _| { called.set(true); 0 });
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
            |_, _, _, _, _| panic!("mismatched inner request dispatched"));
        assert_eq!(code, 2);
        assert!(output.is_empty());
    }
}

#[test]
fn valid_gate_requires_exact_command_and_envelope_size_counts_wrapper() {
    assert!(parse_command(&args("build", FULL)).is_some());
    let bytes = envelope(FULL, &inner(7, 1));
    assert!(bytes.len() <= MAX_REQUEST_BYTES);
    assert_eq!(cli_with(&args("build", FULL), None, Cursor::new(bytes), Vec::new(), |_, _, _, _, _| panic!("missing SSH command dispatched")), 2);
}

#[test]
fn clock_doubtful_boundary_is_strict_and_unavailable_clock_only_allows_known_read_ops() {
    assert_eq!(clock_ok("start", 100_000, Some(220_000)), Ok(()));
    assert_eq!(clock_ok("start", 100_000, Some(220_001)), Err("clock_doubtful"));
    assert_eq!(clock_ok("start", 220_000, Some(100_000)), Ok(()));
    assert_eq!(clock_ok("put", 220_001, Some(100_000)), Err("clock_doubtful"));
    assert_eq!(clock_ok("status", 100_000, Some(220_001)), Ok(()));
    assert_eq!(clock_ok("agent_suspend", 100_000, Some(220_001)), Ok(()));
    assert_eq!(clock_ok("agent_start", 100, None), Err("clock_doubtful"));
    assert_eq!(clock_ok("agent_status", 100, None), Ok(()));
    assert_eq!(clock_ok("agent_result", 100, None), Ok(()));
}

fn temp_root() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("aether-gate-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[test]
fn state_id_is_initialized_only_by_unbound_valid_hello_and_mismatch_fails_closed() {
    let root = temp_root();
    let state_file = root.join(".aether-state-id");
    assert!(authorize_state(&root, "status", 10, None, Some(10)).is_err());
    assert!(!state_file.exists());
    assert_eq!(authorize_state(&root, "hello", 1, None, Some(120_002)), Err("clock_doubtful"));
    assert!(!state_file.exists());
    let id = authorize_state(&root, "hello", 10, None, Some(10)).unwrap();
    assert_eq!(id.len(), 64);
    assert!(id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(authorize_state(&root, "status", 10, Some(&id), Some(10)), Ok(id.clone()));
    assert_eq!(authorize_state(&root, "start", 10, Some(OTHER), Some(10)), Err("state_changed"));
    assert_eq!(authorize_state(&root, "hello", 10, None, Some(10)), Ok(id));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn malformed_state_id_is_not_repaired_or_overwritten() {
    let root = temp_root();
    let path = root.join(".aether-state-id");
    std::fs::write(&path, "bad").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(authorize_state(&root, "hello", 10, None, Some(10)), Err("state_changed"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "bad");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn concurrent_first_hellos_share_one_durable_state_id() {
    let root = temp_root();
    let ids = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8).map(|_| {
            let root = root.clone();
            scope.spawn(move || authorize_state(&root, "hello", 10, None, Some(10)).unwrap())
        }).collect();
        handles.into_iter().map(|handle| handle.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(ids.iter().all(|id| id == &ids[0]));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn legacy_serve_entries_are_local_only() {
    assert!(legacy_serve_allowed(false, false));
    assert!(!legacy_serve_allowed(false, true));
    assert!(!legacy_serve_allowed(true, false));
    assert!(!legacy_serve_allowed(true, true));
}

#[test]
fn only_the_bound_agent_key_can_request_an_exact_attach() {
    let key = parse_command(&args("agent", FULL)).unwrap();
    let build = parse_command(&args("build", FULL)).unwrap();
    let run = "a".repeat(32);
    let line = format!("/usr/local/bin/aether-node attach --client {FULL} --state {OTHER} --run {run} --spec {FULL}");
    assert_eq!(attach(&key, &line), Some((OTHER, run.as_str(), FULL)));
    assert_eq!(attach(&build, &line), None);
    for bad in [line.replace("attach ", "attach  "), line.replace("--spec", "--run"),
        line.replace(FULL, OTHER), line.replace(OTHER, "no"), line.replace(&run, "A"),
        format!("{line} "), format!("{line};sh"), format!("{line}\n")] {
        assert!(attach(&key, &bad).is_none());
    }
}
