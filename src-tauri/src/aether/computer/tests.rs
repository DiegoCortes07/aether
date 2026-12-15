use super::*;
use std::sync::atomic::Ordering;

#[test]
fn computer_worker_rejects_unbound_stdio_and_revoked_requests() {
    #[cfg(windows)]
    assert!(!worker::trusted_parent(0));
    let stopped = AtomicBool::new(true);
    let result = run(
        Request::Identify(1),
        &stopped,
        Instant::now() + Duration::from_secs(1),
    );
    assert!(matches!(result, Err(e) if e == STOPPED));
    stopped.store(false, Ordering::SeqCst);
    assert!(matches!(run(Request::Identify(1), &stopped, Instant::now()), Err(e) if e == STOPPED));
}

#[test]
fn computer_worker_protocol_refuses_unknown_actions_and_foreign_arguments() {
    for raw in [
        r#"{"kind":"click","x":0,"y":0,"hwnd":1}"#,
        r#"{"kind":"shell","command":"noop"}"#,
    ] {
        assert!(serde_json::from_str::<Action>(raw).is_err());
    }
}
