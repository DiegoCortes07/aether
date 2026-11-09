use super::*;
use crate::observer::api::{Request, Response};
use crate::observer::protocol::Session;
use crate::observer::windows_pipe::PipeStream;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

// Generated fixtures stay in the ignored build tree, never real app-data roots.
fn temp_root() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("observer-cli-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    path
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

#[test]
fn already_owned_root_reports_exit_3_without_creating_a_pipe() {
    let path = temp_root();
    let root = DataRoot::new(path.clone()).unwrap();
    let _held = Ownership::try_acquire(&root).unwrap().unwrap();
    let (code, message) = execute(&args(&["--data-root", path.to_str().unwrap()]));
    assert_eq!((code, message.as_str()), (3, "observer already running for this data root"));
    assert!(PipeStream::connect(&label(&root), Duration::from_millis(100)).is_err());
}

#[test]
fn missing_root_is_a_runtime_error_and_is_not_created() {
    let path = temp_root().join("absent");
    let (code, message) = execute(&args(&["--data-root", path.to_str().unwrap()]));
    assert_eq!((code, message.as_str()), (1, "cannot open the observer data root"));
    assert!(!path.exists());
}

#[test]
fn serves_status_without_capture_until_authenticated_stop_then_releases_ownership() {
    let path = temp_root();
    let root = DataRoot::new(path.clone()).unwrap();
    let name = label(&root);
    let argv = args(&["--data-root", path.to_str().unwrap()]);
    let server = std::thread::spawn(move || execute(&argv));
    let started = Instant::now();
    let stream = loop {
        match PipeStream::connect(&name, Duration::from_secs(5)) {
            Ok(stream) => break stream,
            Err(_) => {
                assert!(started.elapsed() < Duration::from_secs(10), "observer never listened");
                sleep(Duration::from_millis(20));
            }
        }
    };
    let mut session = Session::connect(stream, |s| s.verify_peer_user()).unwrap();
    session.write(&Request::Status {}).unwrap();
    match session.read::<Response>().unwrap() {
        Response::Status { capture_enabled, highwater, .. } => assert_eq!((capture_enabled, highwater), (false, 0)),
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
    assert!(Ownership::try_acquire(&root).unwrap().is_some());
}
