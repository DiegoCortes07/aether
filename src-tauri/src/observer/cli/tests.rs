use super::*;
use crate::observer::api::{Request, Response};
use crate::observer::protocol::Session;
use crate::observer::ipc::IpcStream;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

// Generated fixtures stay in the ignored build tree, never real app-data roots.
fn temp_root() -> crate::observer::headless::tests::Temp {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("observer-cli-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    crate::observer::headless::tests::Temp(path)
}

fn args(items: &[&str]) -> Vec<OsString> { items.iter().map(OsString::from).collect() }

const USAGE_LINE: &str = "usage: aether-observer --data-root <absolute path>";

#[test]
fn parse_accepts_exactly_one_absolute_root() {
    let root = temp_root();
    let parsed = parse(&[OsString::from("--data-root"), root.clone().into_os_string()]).unwrap();
    assert_eq!(parsed.as_path(), root.as_path());
}

#[test]
fn parse_rejects_everything_else_with_fixed_messages() {
    let root = temp_root();
    let root = root.to_str().unwrap();
    for items in [
        vec![], vec!["--data-root"], vec!["--other", root], vec![root], vec!["--data-root", root, "extra"],
        vec!["--data-root", root, "--data-root", root], vec!["--help"], vec!["--data-root=x"],
    ] {
        let failure = parse(&args(&items)).unwrap_err();
        assert_eq!((failure.code(), failure.message()), (2, USAGE_LINE), "{items:?}");
    }
    let failure = parse(&args(&["--data-root", "relative\\dir"])).unwrap_err();
    assert_eq!((failure.code(), failure.message()), (2, "data root must be absolute"));
}

#[test]
fn rejected_input_creates_nothing() {
    let base = temp_root();
    let before = fs::read_dir(&base).unwrap().count();
    let relative = format!("{}-rel", base.file_name().unwrap().to_str().unwrap());
    for items in [vec![], vec!["--data-root", relative.as_str()], vec!["--bogus"]] {
        assert_eq!(execute(&args(&items)).0, 2);
    }
    assert_eq!(fs::read_dir(&base).unwrap().count(), before);
    assert!(!PathBuf::from(&relative).exists());
}

#[test]
fn fnv1a_matches_published_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

#[cfg(windows)]
#[test]
fn label_hashes_utf16_le_code_units_of_the_spelling_as_given() {
    // r"C:\x" as UTF-16LE bytes: 43 00 3a 00 5c 00 78 00
    let root = |s: &str| DataRoot::new(PathBuf::from(s)).unwrap();
    let expected = format!("v1-{:016x}", fnv1a64(&[0x43, 0, 0x3a, 0, 0x5c, 0, 0x78, 0]));
    assert_eq!(label(&root(r"C:\x")), expected);
    assert_eq!(label(&root(r"C:\x")), label(&root(r"C:\x")));
    assert_ne!(label(&root(r"C:\x")), label(&root(r"C:\X")));
    assert_ne!(label(&root(r"C:\x")), label(&root(r"C:\x\")));
    let text = label(&root(r"C:\x"));
    assert!(text.len() == 19 && text.starts_with("v1-")
        && text[3..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

#[cfg(unix)]
#[test]
fn label_hashes_the_raw_bytes_of_the_spelling_as_given() {
    use std::os::unix::ffi::OsStringExt;
    let root = |s: &str| DataRoot::new(PathBuf::from(s)).unwrap();
    // Pinned, so the label of an existing install never changes by accident.
    assert_eq!(label(&root("/tmp/aether-x")), "v1-f72dbff70f697e48");
    assert_eq!(label(&root("/tmp/aether-x")), format!("v1-{:016x}", fnv1a64(b"/tmp/aether-x")));
    assert_eq!(label(&root("/tmp/aether-x")), label(&root("/tmp/aether-x")));
    assert_ne!(label(&root("/tmp/aether-x")), label(&root("/tmp/Aether-x")));
    assert_ne!(label(&root("/tmp/aether-x")), label(&root("/tmp/aether-x/")));
    let raw = DataRoot::new(PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/\xff".to_vec()))).unwrap();
    assert_eq!(label(&raw), format!("v1-{:016x}", fnv1a64(b"/tmp/\xff")), "a root that is not UTF-8 is hashed as spelled");
    let text = label(&root("/tmp/aether-x"));
    assert!(text.len() == 19 && text.starts_with("v1-")
        && text[3..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

#[test]
fn already_owned_root_reports_exit_3_without_creating_a_pipe() {
    let path = temp_root();
    let root = DataRoot::new(path.clone()).unwrap();
    let _held = Ownership::try_acquire(&root).unwrap().unwrap();
    let (code, message) = execute(&args(&["--data-root", path.to_str().unwrap()]));
    assert_eq!((code, message.as_str()), (3, "observer already running for this data root"));
    assert!(IpcStream::connect(&label(&root), Duration::from_millis(100)).is_err());
}

#[test]
fn missing_root_is_a_runtime_error_and_is_not_created() {
    let _port = crate::collector::port_lock();
    let path = temp_root().join("absent");
    let (code, message) = execute(&args(&["--data-root", path.to_str().unwrap()]));
    assert_eq!((code, message.as_str()), (1, "cannot open the observer data root"));
    assert!(!path.exists());
}

/// A free loopback port chosen up front, so tests never touch the real collector port.
fn free_addr() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn config(addr: String) -> Config {
    let mut config = crate::observer::headless::tests::config(&temp_root(), true);
    config.addr = addr;
    config
}

fn connect(name: &str) -> Session<IpcStream> {
    let started = Instant::now();
    loop {
        match IpcStream::connect(name, Duration::from_secs(5)) {
            Ok(stream) => return Session::connect(stream, |s| s.verify_peer_user()).unwrap(),
            Err(_) => {
                assert!(started.elapsed() < Duration::from_secs(10), "observer never listened");
                sleep(Duration::from_millis(20));
            }
        }
    }
}

fn post_hook(addr: &str, body: &str) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(stream, "POST /hooks/claude HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
}

#[test]
fn captures_and_persists_until_authenticated_stop_then_releases_everything() {
    let _port = crate::collector::port_lock();
    let path = temp_root();
    let root = DataRoot::new(path.clone()).unwrap();
    let name = label(&root);
    let addr = free_addr();
    let argv = args(&["--data-root", path.to_str().unwrap()]);
    let cfg = config(addr.clone());
    let server = std::thread::spawn(move || execute_with(&argv, cfg));
    let mut session = connect(&name);
    session.write(&Request::Status {}).unwrap();
    match session.read::<Response>().unwrap() {
        Response::Status { capture_enabled, highwater, .. } => assert_eq!((capture_enabled, highwater), (true, 0)),
        other => panic!("unexpected response {other:?}"),
    }
    post_hook(&addr, r#"{"session_id":"s","cwd":"/p","hook_event_name":"SessionEnd"}"#);
    session.write(&Request::EventsAfter { cursor: None, limit: 10 }).unwrap();
    match session.read::<Response>().unwrap() {
        Response::Events { page, .. } => assert_eq!(page.events.len(), 1),
        other => panic!("unexpected response {other:?}"),
    }
    session.write(&Request::Stop {}).unwrap();
    let _ = session.read::<Response>();
    let stopped = Instant::now();
    while !server.is_finished() {
        assert!(stopped.elapsed() < Duration::from_secs(10), "observer did not stop");
        sleep(Duration::from_millis(20));
    }
    assert_eq!(server.join().unwrap().0, 0);
    assert!(std::net::TcpStream::connect(&addr).is_err(), "collector joined and released");
    assert_eq!(crate::persistence::Memory::open(&root.memory_path()).unwrap().session("s").unwrap().status, "closed");
    assert!(Ownership::try_acquire(&root).unwrap().is_some());
}

#[test]
fn collector_bind_failure_is_a_runtime_error_that_releases_the_guard_and_creates_no_pipe() {
    let _port = crate::collector::port_lock();
    let path = temp_root();
    let root = DataRoot::new(path.clone()).unwrap();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = config(occupied.local_addr().unwrap().to_string());
    let (code, message) = execute_with(&args(&["--data-root", path.to_str().unwrap()]), cfg);
    assert_eq!((code, message.as_str()), (1, "cannot bind the collector port"));
    assert!(IpcStream::connect(&label(&root), Duration::from_millis(100)).is_err());
    assert!(Ownership::try_acquire(&root).unwrap().is_some());
}

// ---------- --observer-stop ----------

use crate::observer::control::StopError;
use crate::persistence::Memory;

const STOPPED: &str = "observador detenido";
const NOT_RUNNING: &str = "no hay un observador en ejecución para esta carpeta de datos";
const NO_AUDIT: &str = "no se pudo auditar la detención; no se detuvo nada";
const NO_ROOT: &str = "no se pudo resolver la carpeta de datos del observador";
const STOP_USAGE_LINE: &str = "usage: aether-tui --observer-stop [--data-root <absolute path>]";

/// A root whose database exists, as a real observer's does.
fn audited_root() -> (crate::observer::headless::tests::Temp, DataRoot) {
    let base = temp_root();
    let root = DataRoot::new(base.0.clone()).unwrap();
    drop(Memory::open(&root.memory_path()).unwrap());
    (base, root)
}

fn audit_statuses(root: &DataRoot) -> Vec<String> {
    Memory::open(&root.memory_path()).unwrap().audit_list(10).into_iter().map(|e| e.execution_status).collect()
}

fn never(_: &str, _: Duration) -> Result<(), StopError> { panic!("must not connect") }

#[test]
fn stop_parse_accepts_nothing_or_exactly_one_absolute_root() {
    let failed = |items: &[&str]| parse_stop(&args(items)).map(|_| ()).unwrap_err();
    assert!(parse_stop(&args(&[])).unwrap().is_none());
    let base = temp_root();
    let given = base.0.to_str().unwrap().to_owned();
    assert_eq!(parse_stop(&args(&["--data-root", &given])).unwrap().unwrap().as_path(), base.0.as_path());
    assert_eq!(failed(&["--data-root", "relative"]), Failure(2, "data root must be absolute"));
    for items in [vec!["--data-root"], vec!["--bogus"], vec!["--data-root", &given, "x"], vec![&given]] {
        assert_eq!(failed(&items), Failure(2, STOP_USAGE_LINE), "{items:?}");
    }
}

#[test]
fn a_usage_error_exits_2_and_touches_nothing() {
    let (base, root) = audited_root();
    let before = fs::read_dir(&base.0).unwrap().count();
    let (code, message) = stop_with(&args(&["--bogus"]), || panic!("no root lookup"), never);
    assert_eq!((code, message.as_str()), (2, STOP_USAGE_LINE));
    assert_eq!(fs::read_dir(&base.0).unwrap().count(), before);
    assert!(audit_statuses(&root).is_empty());
}

#[test]
fn a_stopped_observer_exits_0_with_the_fixed_line_and_one_ok_audit_row() {
    let (base, root) = audited_root();
    let given = base.0.to_str().unwrap().to_owned();
    let mut seen = None;
    let (code, message) = stop_with(&args(&["--data-root", &given]), || panic!("root was given"), |label, _| { seen = Some(label.to_owned()); Ok(()) });
    assert_eq!((code, message.as_str()), (0, STOPPED));
    assert_eq!(seen, Some(label(&root)));
    assert_eq!(audit_statuses(&root), ["ok"]);
}

#[test]
fn without_a_data_root_the_default_one_is_used() {
    let (_base, root) = audited_root();
    let mut seen = None;
    let (code, _) = stop_with(&args(&[]), || Some(DataRoot::new(root.as_path().to_path_buf()).unwrap()), |label, _| { seen = Some(label.to_owned()); Ok(()) });
    assert_eq!(code, 0);
    assert_eq!(seen, Some(label(&root)));
}

#[test]
fn an_unresolvable_default_root_exits_1_with_a_fixed_message() {
    assert_eq!(stop_with(&args(&[]), || None, never), (1, NO_ROOT.to_owned()));
}

#[test]
fn no_observer_running_exits_1_through_the_real_stop_and_audits_the_failure() {
    let (base, root) = audited_root();
    let given = base.0.to_str().unwrap().to_owned();
    let (code, message) = stop_with(&args(&["--data-root", &given]), || None, crate::observer::control::stop);
    assert_eq!((code, message.as_str()), (1, NOT_RUNNING));
    assert_eq!(audit_statuses(&root), ["failed:unavailable"]);
}

#[test]
fn a_root_without_a_database_stops_nothing_and_creates_nothing() {
    let base = temp_root();
    let given = base.0.to_str().unwrap().to_owned();
    let (code, message) = stop_with(&args(&["--data-root", &given]), || None, never);
    assert_eq!((code, message.as_str()), (1, NO_AUDIT));
    assert!(!DataRoot::new(base.0.clone()).unwrap().memory_path().exists());
}

#[test]
fn other_stop_failures_name_the_fixed_word() {
    let (base, _root) = audited_root();
    let given = base.0.to_str().unwrap().to_owned();
    for (error, word) in [(StopError::Busy, "busy"), (StopError::Rejected, "rejected"), (StopError::Broken, "broken"), (StopError::Unexpected, "unexpected")] {
        let (code, message) = stop_with(&args(&["--data-root", &given]), || None, |_, _| Err(error));
        assert_eq!((code, message), (1, format!("no se pudo detener el observador ({word})")));
    }
}

#[test]
fn a_server_failure_names_its_fixed_reason_on_unix_and_never_an_os_message() {
    let ours = io::Error::new(io::ErrorKind::PermissionDenied, "observer socket folder is accessible to other users");
    let os = io::Error::from_raw_os_error(13);
    #[cfg(unix)]
    assert_eq!(server_failure(&ours), "observer server failed: observer socket folder is accessible to other users");
    #[cfg(windows)]
    assert_eq!(server_failure(&ours), "observer server failed");
    assert_eq!(server_failure(&os), "observer server failed", "an OS error text may carry more than a fixed sentence");
}
