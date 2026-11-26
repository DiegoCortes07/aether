//! Argument handling of `aether-tui --observer` (the helper dispatch every client executable shares). Designed by the independent verifier of T6c5a.
#![cfg(windows)]
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::process::{Command, Stdio};
const APP: &str = env!("CARGO_BIN_EXE_aether-tui");
fn run(args: Vec<OsString>) -> (i32, String, String) {
    let o = Command::new(APP).arg("--observer").args(args).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped()).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    (o.status.code().unwrap(), text(&o.stdout), text(&o.stderr))
}
#[test]
fn lone_surrogate_relative_is_not_absolute_exit2() {
    let v = OsString::from_wide(&['r' as u16, 0xD800, 'x' as u16]);
    assert_eq!(run(vec!["--data-root".into(), v]),
        (2, String::new(), "aether-observer: data root must be absolute\n".into()));
}
#[test]
fn lone_surrogate_absolute_missing_exit1_and_nothing_created() {
    let base = std::env::temp_dir().join(format!("probe-args-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let mut w: Vec<u16> = base.join("miss").as_os_str().encode_wide().collect();
    w.push(0xD800);
    assert_eq!(run(vec!["--data-root".into(), OsString::from_wide(&w)]),
        (1, String::new(), "aether-observer: cannot open the observer data root\n".into()));
    assert_eq!(std::fs::read_dir(&base).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&base);
}
#[test]
fn flags_after_observer_are_usage_errors_not_desktop() {
    for a in [vec!["--quit"], vec!["--terminal-host"], vec!["--observer"], vec!["--data-root", "C:/x", "--quit"]] {
        let r = run(a.iter().map(OsString::from).collect());
        assert_eq!(r.0, 2, "{a:?} -> {r:?}");
        assert!(r.1.is_empty());
    }
}
