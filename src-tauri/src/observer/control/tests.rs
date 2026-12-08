use super::*;
use crate::observer::api::HostStatus;
use crate::observer::server::serve;
use crate::observer::protocol::Session;
#[cfg(windows)]
use crate::observer::windows_pipe::CreateNamedPipeW;
use crate::observer::ipc::LocalIpcEndpoint;
use crate::store::EventStore;
use crate::usage::UsageStore;
#[cfg(windows)]
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{scope, sleep};

const WAIT: Duration = Duration::from_secs(2);

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("control-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Runs the real `serve` on a unique pipe; the server is always stopped and joined, even if `body` panics.
fn with_server<R>(name: &str, timeout: Duration, body: impl FnOnce(&AtomicBool) -> R) -> (R, std::io::Result<()>) {
    struct StopOnDrop<'a>(&'a AtomicBool);
    impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
    let (events, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    scope(|s| {
        let server = s.spawn(|| serve(name, timeout, &events, &usage, || HostStatus { capture_enabled: true }, &stop));
        let guard = StopOnDrop(&stop);
        let result = body(&stop);
        drop(guard);
        (result, server.join().unwrap())
    })
}

/// `stop` retried while the server has not started listening yet.
fn stop_when_listening(name: &str) -> Result<(), StopError> {
    let started = Instant::now();
    loop {
        match stop(name, WAIT) {
            Err(StopError::Unavailable) if started.elapsed() < Duration::from_secs(10) => sleep(Duration::from_millis(20)),
            other => return other,
        }
    }
}

#[test]
fn stop_is_acknowledged_and_the_server_returns_ok_and_ends() {
    let name = label();
    let (result, served) = with_server(&name, Duration::from_millis(200), |stop_flag| {
        let result = stop_when_listening(&name);
        let started = Instant::now();
        while !stop_flag.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(5) { sleep(Duration::from_millis(10)); }
        (result, stop_flag.load(Ordering::SeqCst))
    });
    assert_eq!(result, (Ok(()), true), "the server itself must raise its stop flag");
    assert!(served.is_ok());
}

#[test]
fn no_server_is_unavailable_and_fast() {
    let started = Instant::now();
    assert_eq!(stop(&label(), WAIT), Err(StopError::Unavailable));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn an_invalid_label_is_rejected() {
    assert_eq!(stop("a/b", WAIT), Err(StopError::Rejected));
}


#[test]
fn a_held_instance_is_busy_within_the_timeout_and_the_server_is_not_stopped() {
    let name = label();
    let (outcome, served) = with_server(&name, Duration::from_secs(3), |stop_flag| {
        let started = Instant::now();
        let holder = loop {
            match IpcStream::connect(&name, WAIT) {
                Ok(stream) => break Session::connect(stream, |s| s.verify_peer_user()).unwrap(),
                Err(_) if started.elapsed() < Duration::from_secs(10) => sleep(Duration::from_millis(20)),
                Err(e) => panic!("server never listened: {e}"),
            }
        };
        let asked = Instant::now();
        let busy = stop(&name, Duration::from_millis(300));
        let waited = asked.elapsed();
        let flagged = stop_flag.load(Ordering::SeqCst);
        drop(holder);
        (busy, waited, flagged)
    });
    // A pipe has one instance, so a held pipe is refused at connect (`Busy`). A socket queues the client, which then
    // waits in vain for the server's hello answer: the handshake deadline reads as `Rejected` (see `unix_socket`).
    assert_eq!(outcome.0, Err(if cfg!(windows) { StopError::Busy } else { StopError::Rejected }));
    assert!(outcome.1 >= Duration::from_millis(250) && outcome.1 < Duration::from_secs(2), "{:?}", outcome.1);
    assert!(!outcome.2, "a busy attempt must not stop the observer");
    assert!(served.is_ok());
}

#[cfg(unix)]
#[test]
fn a_same_user_file_squatting_on_the_socket_path_is_rejected_and_left_alone() {
    let name = label();
    let path = crate::observer::unix_socket::prepared_path(&name);
    std::fs::write(&path, b"squatter").unwrap();
    assert_eq!(stop(&name, WAIT), Err(StopError::Rejected));
    assert_eq!(std::fs::read(&path).unwrap(), b"squatter");
    std::fs::remove_file(&path).unwrap();
}

#[cfg(windows)]
#[test]
fn a_same_user_squatter_with_a_default_descriptor_is_rejected() {
    let name = label();
    let wide: Vec<u16> = format!(r"\\.\pipe\aether-observer-{name}{}", '\0').encode_utf16().collect();
    // DUPLEX | FIRST_PIPE_INSTANCE | OVERLAPPED; BYTE | READMODE_BYTE | WAIT | REJECT_REMOTE_CLIENTS.
    let raw = unsafe { CreateNamedPipeW(wide.as_ptr(), 3 | 0x0008_0000 | 0x4000_0000, 8, 255, 4096, 4096, 0, std::ptr::null_mut()) };
    assert_ne!(raw as isize, -1);
    let _squatter = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert_eq!(stop(&name, WAIT), Err(StopError::Rejected));
}

/// A server that answers the request with `answer` instead of `Stopping`.
fn answered_with(answer: Response) -> Result<(), StopError> {
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    scope(|s| {
        let server = s.spawn(|| {
            let stream = endpoint.accept(WAIT).unwrap();
            let mut session = Session::accept(stream, |s: &IpcStream| s.verify_peer_user()).unwrap();
            assert_eq!(session.read::<Request>().unwrap(), Request::Stop {});
            session.write(&answer).unwrap();
        });
        let result = stop(&name, WAIT);
        server.join().unwrap();
        result
    })
}

#[test]
fn any_answer_other_than_stopping_is_unexpected() {
    assert_eq!(answered_with(Response::Usage { usage: vec![], claude_status: None, agy_status: None }), Err(StopError::Unexpected));
    assert_eq!(answered_with(Response::Error { code: crate::observer::api::ErrorCode::Internal }), Err(StopError::Unexpected));
    assert_eq!(answered_with(Response::Stopping {}), Ok(()));
}

#[test]
fn a_peer_that_hangs_up_without_answering_is_broken() {
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let result = scope(|s| {
        let server = s.spawn(|| {
            let stream = endpoint.accept(WAIT).unwrap();
            let mut session = Session::accept(stream, |s: &IpcStream| s.verify_peer_user()).unwrap();
            let _ = session.read::<Request>();
        });
        let result = stop(&name, WAIT);
        server.join().unwrap();
        result
    });
    assert_eq!(result, Err(StopError::Broken));
}

#[test]
fn the_words_are_fixed() {
    let words: Vec<_> = [StopError::Unavailable, StopError::Busy, StopError::Rejected, StopError::Broken, StopError::Unexpected].map(StopError::word).to_vec();
    assert_eq!(words, ["unavailable", "busy", "rejected", "broken", "unexpected"]);
}

// ---- the command core: mode gate and audit ----

fn calls() -> std::cell::Cell<u32> { std::cell::Cell::new(0) }

#[test]
fn outside_client_mode_nothing_is_attempted_and_nothing_is_written() {
    let memory = Memory::open_in_memory().unwrap();
    for mode in [Mode::Owner, Mode::Unguarded] {
        let called = calls();
        let result = run(mode, Some("x"), Some(&memory), 1, WAIT, |_, _| { called.set(called.get() + 1); Ok(()) });
        assert_eq!(result, Err("not_client"));
        assert_eq!(called.get(), 0);
    }
    assert!(memory.audit_list(10).is_empty());
}

#[test]
fn a_successful_stop_writes_exactly_one_ok_row() {
    let memory = Memory::open_in_memory().unwrap();
    let seen = std::cell::RefCell::new(None);
    let result = run(Mode::Client, Some("v1-abc"), Some(&memory), 4_242, WAIT, |label, timeout| { *seen.borrow_mut() = Some((label.to_owned(), timeout)); Ok(()) });
    assert_eq!(result, Ok(()));
    assert_eq!(seen.into_inner(), Some(("v1-abc".to_owned(), WAIT)));
    let rows = memory.audit_list(10);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((row.action_kind.as_str(), row.timestamp, row.approved_by_user, row.execution_status.as_str()), ("observer_stop", 4_242, true, "ok"));
    assert_eq!((row.target_session.as_deref(), row.payload.as_str()), (None, "{}"));
}

#[test]
fn a_failed_stop_writes_exactly_one_row_with_the_fixed_word() {
    for error in [StopError::Unavailable, StopError::Busy, StopError::Rejected, StopError::Broken, StopError::Unexpected] {
        let memory = Memory::open_in_memory().unwrap();
        assert_eq!(run(Mode::Client, Some("v1-abc"), Some(&memory), 7, WAIT, |_, _| Err(error)), Err(error.word()));
        let rows = memory.audit_list(10);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].action_kind.as_str(), rows[0].execution_status.clone(), rows[0].payload.as_str()), ("observer_stop", format!("failed:{}", error.word()), "{}"));
    }
}

#[test]
fn without_an_audit_log_nothing_is_stopped() {
    let called = calls();
    assert_eq!(run(Mode::Client, Some("x"), None, 1, WAIT, |_, _| { called.set(1); Ok(()) }), Err("audit_unavailable"));
    assert_eq!(called.get(), 0);
}

// ---- structural: control.rs is the only sender of `Request::Stop` ----

/// Identifier / punctuation tokens of `src` without comments, so spacing and line breaks cannot hide a path.
fn tokens(src: &str) -> Vec<String> {
    let code: String = src.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    let (mut out, mut word) = (Vec::new(), String::new());
    for c in code.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' { word.push(c); continue; }
        if !word.is_empty() { out.push(std::mem::take(&mut word)); }
        if !c.is_whitespace() { out.push(c.to_string()); }
    }
    out
}

/// Whether the source can name the `Stop` request: `Request::Stop` (any spacing), an alias
/// (`Request as X` then `X::Stop`), a braced import (`Request::{.., Stop, ..}`) or a glob
/// (`Request::*` / `api::*`) followed by a bare `Stop {`.
fn mentions_stop_request(src: &str) -> bool {
    let t = tokens(src);
    let path = |i: usize, name: &str| t.get(i).is_some_and(|x| x == name) && t.get(i + 1).is_some_and(|x| x == ":") && t.get(i + 2).is_some_and(|x| x == ":");
    let mut names = vec!["Request".to_owned()];
    for i in 0..t.len() {
        if t[i] == "Request" && t.get(i + 1).is_some_and(|x| x == "as") { if let Some(alias) = t.get(i + 2) { names.push(alias.clone()); } }
    }
    let glob = (0..t.len()).any(|i| (path(i, "Request") || path(i, "api")) && t.get(i + 3).is_some_and(|x| x == "*"));
    let bare = glob && t.windows(2).any(|w| w[0] == "Stop" && w[1] == "{");
    let direct = (0..t.len()).any(|i| names.iter().any(|n| path(i, n) && t.get(i + 3).is_some_and(|x| x == "Stop")));
    let braced = (0..t.len()).any(|i| path(i, "Request") && t.get(i + 3).is_some_and(|x| x == "{") && t[i + 4..].iter().take_while(|x| *x != "}").any(|x| x == "Stop"));
    direct || braced || bare
}

#[test]
fn the_matcher_catches_aliases_spacing_braces_and_globs() {
    for hit in [
        "let r = Request::Stop {};",
        "let r = Request :: Stop {};",
        "let r = Request\n    ::\n    Stop {};",
        "use crate::observer::api::Request as Q;\nlet r = Q::Stop {};",
        "use crate::observer::api::{Request as Q, Response};\nQ :: Stop {}",
        "use crate::observer::api::Request::{Status, Stop};\nlet r = Stop {};",
        "use crate::observer::api::Request::*;\nlet r = Stop {};",
        "use crate::observer::api::*;\nlet r = Request::Stop {};",
        "use crate::observer::api::*;\nuse Request::*;\nsend(Stop {})",
    ] { assert!(mentions_stop_request(hit), "missed: {hit}"); }
    for miss in [
        "// Request::Stop is only mentioned here\nlet r = Request::Status {};",
        "match r { Response::Stopping {} => {} }",
        "use crate::observer::api::Request as Q;\nlet r = Q::Status {};",
        "enum Mode { Stop {} }",
        "let r = Request::Stopped;",
    ] { assert!(!mentions_stop_request(miss), "false hit: {miss}"); }
}

/// The only files allowed to name the request, by path under `src/`: api (definition and dispatch), server
/// (honours it), control (the one sender) and the tests that exercise them.
const MAY_NAME_STOP: [&str; 9] = [
    "observer/api.rs", "observer/api/tests.rs", "observer/server.rs", "observer/server/tests.rs",
    "observer/control.rs", "observer/control/tests.rs", "observer/control/probes.rs",
    "observer/cli/tests.rs", "observer/mirror/transport/tests.rs",
];

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { rust_files(&path, out); } else if path.extension().is_some_and(|e| e == "rs") { out.push(path); }
    }
}

#[test]
fn only_control_sends_the_stop_request() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() > 50, "the scan must see the source tree");
    let offenders: Vec<String> = files.iter()
        .map(|p| p.strip_prefix(&src).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"))
        .filter(|rel| !MAY_NAME_STOP.contains(&rel.as_str()))
        .filter(|rel| mentions_stop_request(&std::fs::read_to_string(src.join(rel)).unwrap()))
        .collect();
    assert!(offenders.is_empty(), "Request::Stop outside control.rs: {offenders:?}");
    let transport = std::fs::read_to_string(src.join("observer/mirror/transport.rs")).unwrap();
    assert!(!mentions_stop_request(&transport) && !transport.contains("Stop {}"));
}

#[test]
fn an_automatic_replacement_is_recorded_under_its_own_kind_and_never_as_a_user_approval() {
    let memory = Memory::open_in_memory().unwrap();
    let result = run_as(Origin::Replacement, Mode::Client, Some("v1-abc"), Some(&memory), 77, WAIT, |_, _| Ok(()));
    assert_eq!(result, Ok(()));
    let row = &memory.audit_list(10)[0];
    assert_eq!((row.action_kind.as_str(), row.approved_by_user, row.execution_status.as_str()), ("observer_replace", false, "ok"));
    // It fails closed like the user's stop, and a failed attempt keeps the kind and the fixed word.
    assert_eq!(run_as(Origin::Replacement, Mode::Client, Some("v1-abc"), None, 78, WAIT, |_, _| Ok(())), Err("audit_unavailable"));
    let failed = Memory::open_in_memory().unwrap();
    assert_eq!(run_as(Origin::Replacement, Mode::Client, Some("v1-abc"), Some(&failed), 79, WAIT, |_, _| Err(StopError::Busy)), Err("busy"));
    let row = &failed.audit_list(10)[0];
    assert_eq!((row.action_kind.as_str(), row.approved_by_user, row.execution_status.as_str()), ("observer_replace", false, "failed:busy"));
    // The user's own path is untouched.
    let theirs = Memory::open_in_memory().unwrap();
    run(Mode::Client, Some("v1-abc"), Some(&theirs), 80, WAIT, |_, _| Ok(())).unwrap();
    assert_eq!((theirs.audit_list(10)[0].action_kind.as_str(), theirs.audit_list(10)[0].approved_by_user), ("observer_stop", true));
}

/// The client's peer check really runs: with a server that is "not us" nothing is written, `stop` says `Rejected`, and the
/// fake server read no byte at all. Mutation: with the check skipped the client sends its hello (bytes > 0).
#[cfg(unix)]
#[test]
fn a_server_the_check_refuses_is_rejected_before_any_byte_is_sent() {
    use crate::observer::unix_socket::{another_uid, pretend_to_be};
    use std::io::Read;
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let (result, read) = scope(|s| {
        let server = s.spawn(|| {
            let mut stream = endpoint.accept(WAIT).unwrap();
            let mut buffer = [0u8; 64];
            stream.read(&mut buffer).unwrap_or(0) // EOF (or a deadline) is zero bytes
        });
        let result = {
            let _me = pretend_to_be(another_uid);
            stop(&name, WAIT)
        };
        (result, server.join().unwrap())
    });
    assert_eq!(result, Err(StopError::Rejected));
    assert_eq!(read, 0, "the client wrote to a peer it refused");
}
