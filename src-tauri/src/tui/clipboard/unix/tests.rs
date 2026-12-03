use super::*;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

/// A `PATH` lookup that knows these tools, each at `/usr/bin/<name>`.
fn tools(have: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> {
    move |name| have.contains(&name).then(|| p(&format!("/usr/bin/{name}")))
}

// ---------- which backend: a pure function of the environment and the tools ----------

#[test]
fn a_wayland_session_uses_wl_copy_and_wl_paste_even_when_x11_tools_exist() {
    let all = &["wl-copy", "wl-paste", "xclip", "xsel"];
    assert_eq!(choose(true, true, tools(all)), Backend::Wayland { copy: Some(p("/usr/bin/wl-copy")), paste: Some(p("/usr/bin/wl-paste")) });
    assert_eq!(choose(true, false, tools(all)), Backend::Wayland { copy: Some(p("/usr/bin/wl-copy")), paste: Some(p("/usr/bin/wl-paste")) });
    // One of the two is enough for a backend; the missing half just has no call.
    assert_eq!(choose(true, false, tools(&["wl-paste"])), Backend::Wayland { copy: None, paste: Some(p("/usr/bin/wl-paste")) });
}

#[test]
fn an_x11_session_prefers_xclip_then_xsel() {
    assert_eq!(choose(false, true, tools(&["xclip", "xsel"])), Backend::Xclip(p("/usr/bin/xclip")));
    assert_eq!(choose(false, true, tools(&["xsel"])), Backend::Xsel(p("/usr/bin/xsel")));
    // Wayland with no wl tools but XWayland's DISPLAY still reaches an X11 tool.
    assert_eq!(choose(true, true, tools(&["xclip"])), Backend::Xclip(p("/usr/bin/xclip")));
}

#[test]
fn no_graphical_session_or_no_tool_is_no_backend() {
    assert_eq!(choose(false, false, tools(&["wl-copy", "wl-paste", "xclip", "xsel"])), Backend::None, "headless: SSH, a server, WSL without WSLg");
    assert_eq!(choose(false, true, tools(&[])), Backend::None);
    assert_eq!(choose(true, false, tools(&["xclip"])), Backend::None, "an X11 tool is not used without DISPLAY");
    assert_eq!(choose(true, true, tools(&[])), Backend::None);
}

// ---------- the exact argv of every call ----------

#[test]
fn every_backend_runs_its_tool_with_these_exact_arguments() {
    let wayland = Backend::Wayland { copy: Some(p("/usr/bin/wl-copy")), paste: Some(p("/usr/bin/wl-paste")) };
    assert_eq!(wayland.copy(), Some(Call { program: p("/usr/bin/wl-copy"), args: &["--type", "text/plain"] }));
    assert_eq!(wayland.paste(), Some(Call { program: p("/usr/bin/wl-paste"), args: &["--no-newline", "--type", "text"] }));
    assert_eq!(wayland.image(), Some(Call { program: p("/usr/bin/wl-paste"), args: &["--type", "image/png"] }));

    let xclip = Backend::Xclip(p("/usr/bin/xclip"));
    assert_eq!(xclip.copy(), Some(Call { program: p("/usr/bin/xclip"), args: &["-selection", "clipboard", "-in"] }));
    assert_eq!(xclip.paste(), Some(Call { program: p("/usr/bin/xclip"), args: &["-selection", "clipboard", "-o"] }));
    assert_eq!(xclip.image(), Some(Call { program: p("/usr/bin/xclip"), args: &["-selection", "clipboard", "-t", "image/png", "-o"] }));

    let xsel = Backend::Xsel(p("/usr/bin/xsel"));
    assert_eq!(xsel.copy(), Some(Call { program: p("/usr/bin/xsel"), args: &["--clipboard", "--input"] }));
    assert_eq!(xsel.paste(), Some(Call { program: p("/usr/bin/xsel"), args: &["--clipboard", "--output"] }));
    assert_eq!(xsel.image(), None, "xsel cannot ask for a type");

    assert_eq!((Backend::None.copy(), Backend::None.paste(), Backend::None.image()), (None, None, None));
    let half = Backend::Wayland { copy: None, paste: Some(p("/usr/bin/wl-paste")) };
    assert_eq!(half.copy(), None);
}

// ---------- the tools are found on PATH, absolute and executable only ----------

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-clipboard-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file(dir: &Path, name: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn a_tool_is_the_first_executable_file_in_an_absolute_directory_of_path() {
    let (first, second) = (scratch("a"), scratch("b"));
    file(&first, "xclip", 0o644); // no execute bit: skipped
    std::fs::create_dir(first.join("xsel")).unwrap(); // a directory is not a tool
    let good = file(&second, "xclip", 0o755);
    file(&second, "xsel", 0o755);
    let path = std::env::join_paths([&first, &second]).unwrap();
    assert_eq!(find_on_path("xclip", Some(&path)), Some(good));
    assert_eq!(find_on_path("xsel", Some(&path)), Some(second.join("xsel")), "the directory named xsel is skipped");
    assert_eq!(find_on_path("wl-copy", Some(&path)), None);
    assert_eq!(find_on_path("xclip", None), None);
    for dir in [first, second] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_relative_or_empty_path_entry_never_supplies_a_tool() {
    let dir = scratch("rel");
    file(&dir, "xclip", 0o755);
    // `.` and an empty entry stand for the current folder; a relative one is resolved against it. None is trusted.
    let relative = Path::new(".").join("xclip");
    assert!(!relative.is_absolute());
    let path = std::env::join_paths(["", ".", "relative/bin"]).unwrap();
    assert_eq!(find_on_path("xclip", Some(&path)), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_relative_path_entry_that_really_reaches_a_folder_with_the_tool_is_still_ignored() {
    let dir = scratch("rel-real");
    let tool = file(&dir, "xclip", 0o755);
    // From the current folder, enough `..` to reach the root and then the scratch folder: it does exist and does hold the tool.
    let depth = std::env::current_dir().unwrap().components().count() - 1;
    let mut relative: PathBuf = std::iter::repeat("..").take(depth).collect();
    relative.extend(dir.components().skip(1));
    assert!(!relative.is_absolute());
    assert!(std::fs::metadata(relative.join("xclip")).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0), "the relative entry reaches an executable xclip");
    let path = std::env::join_paths([&relative]).unwrap();
    assert_eq!(find_on_path("xclip", Some(&path)), None, "a relative entry never supplies a tool");
    // The control: the same folder spelled absolutely supplies it.
    let absolute = std::env::join_paths([&dir]).unwrap();
    assert_eq!(find_on_path("xclip", Some(&absolute)), Some(tool));
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- set: the tool, then OSC 52 ----------

/// A runner that records every call and answers from a script.
#[derive(Default)]
struct Script {
    reads: RefCell<Vec<(Call, usize)>>,
    writes: RefCell<Vec<(Call, Vec<u8>)>>,
    read_answer: RefCell<Option<Result<Vec<u8>, Failure>>>,
    write_fails: bool,
}
impl Script {
    fn answering(answer: Result<Vec<u8>, Failure>) -> Self {
        Self { read_answer: RefCell::new(Some(answer)), ..Self::default() }
    }
}
impl Runner for Script {
    fn read(&self, call: &Call, cap: usize) -> Result<Vec<u8>, Failure> {
        self.reads.borrow_mut().push((call.clone(), cap));
        self.read_answer.borrow_mut().take().unwrap_or(Err(Failure::Io))
    }
    fn write(&self, call: &Call, input: &[u8]) -> io::Result<()> {
        self.writes.borrow_mut().push((call.clone(), input.to_vec()));
        if self.write_fails { Err(io::Error::other("tool failed")) } else { Ok(()) }
    }
}

fn xclip() -> Backend {
    Backend::Xclip(p("/usr/bin/xclip"))
}

#[test]
fn set_goes_through_the_tool_and_not_through_the_terminal_when_it_works() {
    let script = Script::default();
    let mut asked = false;
    set(&xclip(), &script, "hola ñandú", |_| { asked = true; Ok(()) }).unwrap();
    assert!(!asked, "no OSC 52 when the tool took the text");
    assert_eq!(*script.writes.borrow(), [(xclip().copy().unwrap(), "hola ñandú".as_bytes().to_vec())]);
}

#[test]
fn set_with_no_backend_asks_the_terminal_through_osc52_and_runs_no_tool() {
    let script = Script::default();
    let mut sent = None;
    set(&Backend::None, &script, "texto", |t| { sent = Some(t.to_owned()); Ok(()) }).unwrap();
    assert_eq!(sent.as_deref(), Some("texto"));
    assert!(script.writes.borrow().is_empty());
    // A backend with no copy tool (wl-paste only) is the same.
    let half = Backend::Wayland { copy: None, paste: Some(p("/usr/bin/wl-paste")) };
    let mut sent = false;
    set(&half, &script, "texto", |_| { sent = true; Ok(()) }).unwrap();
    assert!(sent);
}

#[test]
fn set_falls_back_to_osc52_when_the_tool_fails() {
    let script = Script { write_fails: true, ..Script::default() };
    let mut sent = None;
    set(&xclip(), &script, "texto", |t| { sent = Some(t.to_owned()); Ok(()) }).unwrap();
    assert_eq!(script.writes.borrow().len(), 1, "the tool was tried first");
    assert_eq!(sent.as_deref(), Some("texto"));
}

#[test]
fn an_osc52_refusal_is_the_error_of_a_copy_nothing_took() {
    let script = Script { write_fails: true, ..Script::default() };
    let long = "x".repeat(super::super::OSC52_LIMIT + 1);
    let error = set(&xclip(), &script, &long, |t| super::super::osc52(t).map(|_| ())).unwrap_err();
    assert_eq!((error.kind(), error.to_string()), (io::ErrorKind::InvalidInput, super::super::OSC52_TOO_LONG.to_owned()));
}

#[test]
fn a_text_over_the_tool_limit_skips_the_tool() {
    let script = Script::default();
    let long = "x".repeat(TEXT_LIMIT + 1);
    let mut sent = false;
    set(&xclip(), &script, &long, |_| { sent = true; Ok(()) }).unwrap();
    assert!(sent && script.writes.borrow().is_empty());
}

// ---------- get ----------

#[test]
fn get_reads_the_text_of_the_tool_and_caps_it() {
    let script = Script::answering(Ok("línea uno\nlínea dos".as_bytes().to_vec()));
    assert_eq!(get(&xclip(), &script).unwrap().as_deref(), Some("línea uno\nlínea dos"));
    assert_eq!(*script.reads.borrow(), [(xclip().paste().unwrap(), TEXT_LIMIT)]);
}

#[test]
fn get_with_no_backend_is_unsupported_not_a_crash() {
    let script = Script::default();
    let error = get(&Backend::None, &script).unwrap_err();
    assert_eq!((error.kind(), error.to_string()), (io::ErrorKind::Unsupported, "sin portapapeles".to_owned()));
    assert!(script.reads.borrow().is_empty());
}

#[test]
fn get_says_none_when_the_clipboard_holds_no_text_and_an_error_when_the_tool_cannot_answer() {
    assert_eq!(get(&xclip(), &Script::answering(Err(Failure::Exit))).unwrap(), None, "a non-zero exit: no text on the clipboard");
    assert_eq!(get(&xclip(), &Script::answering(Ok(Vec::new()))).unwrap(), None);
    for failure in [Failure::Timeout, Failure::Oversize, Failure::Io] {
        assert!(get(&xclip(), &Script::answering(Err(failure))).is_err());
    }
}

// ---------- the image: a PNG, checked ----------

/// The first 33 bytes of a PNG: signature, then an `IHDR` chunk of `width` × `height`.
fn header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = PNG_SIGNATURE.to_vec();
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes
}

#[test]
fn a_png_from_the_clipboard_is_kept_as_it_came() {
    let png = header(16, 16);
    let script = Script::answering(Ok(png.clone()));
    assert_eq!(super::png(&xclip(), &script), Ok(Some(png)));
    assert_eq!(*script.reads.borrow(), [(xclip().image().unwrap(), MAX_PNG)], "the same bound as a DIB, and the exact image call");
}

#[test]
fn bytes_that_are_not_a_png_are_refused_by_their_signature() {
    let mut bad = header(16, 16);
    bad[1] = b'X';
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(bad))), Err(ImageError::Format));
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(b"just some text".to_vec()))), Err(ImageError::Format));
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(PNG_SIGNATURE.to_vec()))), Err(ImageError::Format), "a signature and nothing else");
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(header(0, 5)))), Err(ImageError::Format), "an empty picture");
}

#[test]
fn an_image_over_the_size_cap_is_too_big_whether_the_header_or_the_read_says_so() {
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(header(MAX_SIDE + 1, 1)))), Err(ImageError::TooBig));
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(header(8_000, 8_000)))), Err(ImageError::TooBig), "256 MB of RGBA");
    assert!(super::png(&xclip(), &Script::answering(Ok(header(4_000, 3_000)))).is_ok(), "48 MB of RGBA is within the cap");
    assert_eq!(super::png(&xclip(), &Script::answering(Err(Failure::Oversize))), Err(ImageError::TooBig));
}

#[test]
fn a_clipboard_with_no_image_is_none_and_a_dead_tool_is_a_read_error() {
    assert_eq!(super::png(&xclip(), &Script::answering(Err(Failure::Exit))), Ok(None));
    assert_eq!(super::png(&xclip(), &Script::answering(Ok(Vec::new()))), Ok(None));
    assert_eq!(super::png(&xclip(), &Script::answering(Err(Failure::Timeout))), Err(ImageError::Read));
    let script = Script::default();
    assert_eq!(super::png(&Backend::Xsel(p("/usr/bin/xsel")), &script), Ok(None));
    assert_eq!(super::png(&Backend::None, &script), Ok(None));
    assert!(script.reads.borrow().is_empty(), "xsel and no backend run nothing");
}

// ---------- a saved paste is private ----------

#[test]
fn a_saved_paste_is_a_private_file_in_a_private_new_folder() {
    let root = scratch("paste");
    let dir = root.join("pastes");
    let saved = super::super::save_png(&dir, &header(2, 2), 42).unwrap();
    assert_eq!(saved, dir.join("paste-42-1.png"));
    assert_eq!(std::fs::metadata(&saved).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::read(&saved).unwrap(), header(2, 2));
    // A second paste in the same instant is a new file; the first is never replaced.
    assert_eq!(super::super::save_png(&dir, b"other", 42).unwrap(), dir.join("paste-42-2.png"));
    assert_eq!(std::fs::read(&saved).unwrap(), header(2, 2));
    let _ = std::fs::remove_dir_all(root);
}

// ---------- the real runner, over /bin/sh as a stand-in tool ----------

/// `/bin/sh -c <script>`: the call's arguments are fixed `&'static` strs, so the script is a leaked one.
fn shell(script: String) -> Call {
    Call { program: p("/bin/sh"), args: Box::leak(vec!["-c", Box::leak(script.into_boxed_str())].into_boxed_slice()) }
}

/// Whether process `pid` still runs: a killed process that nobody reaped yet (a zombie) does not.
fn alive(pid: u32) -> bool {
    std::thread::sleep(Duration::from_millis(150)); // a signal sent just before takes a moment to land
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit(')').next().is_some_and(|rest| !rest.trim_start().starts_with('Z')))
}

#[test]
fn the_real_write_hands_over_the_text_and_does_not_wait_for_the_background_owner() {
    let dir = scratch("owner");
    let (copied, pid) = (dir.join("copied"), dir.join("pid"));
    // Like `xclip -in`: read stdin, fork a background owner that outlives the tool, exit at once.
    let call = shell(format!("cat > {}; (sleep 3 >/dev/null 2>&1 & echo $! > {}); exit 0", copied.display(), pid.display()));
    let started = Instant::now();
    System::default().write(&call, "texto ñ".as_bytes()).unwrap();
    assert!(started.elapsed() < Duration::from_millis(1500), "the call returned at once, {:?}", started.elapsed());
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), "texto ñ");
    let owner: u32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    assert!(alive(owner), "the background owner of the selection was not killed");
    // SAFETY: a signal to the one process this test started.
    unsafe { libc::kill(owner as libc::pid_t, libc::SIGKILL) };
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_write_kills_only_the_process_it_started_on_a_timeout() {
    let dir = scratch("stuck");
    let pid = dir.join("pid");
    // A tool that never reads and never exits, with a child of its own in the same group.
    let call = shell(format!("(sleep 30 & echo $! > {}; wait)", pid.display()));
    let started = Instant::now();
    let error = System { timeout: Duration::from_millis(400), ..System::default() }.write(&call, b"x").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let child: u32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    assert!(alive(child), "its group was not signalled");
    // SAFETY: a signal to the one process this test started.
    unsafe { libc::kill(child as libc::pid_t, libc::SIGKILL) };
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_write_reports_a_tool_that_exits_with_a_failure() {
    assert!(System::default().write(&shell("cat >/dev/null; exit 3".to_owned()), b"x").is_err());
    let missing = Call { program: p("/nonexistent/xclip"), args: &[] };
    assert!(System::default().write(&missing, b"x").is_err());
}

#[test]
fn the_real_read_returns_the_output_and_maps_a_failing_exit_and_a_timeout() {
    let system = System::default();
    assert_eq!(system.read(&shell("printf 'abc'".to_owned()), 1024), Ok(b"abc".to_vec()));
    assert_eq!(system.read(&shell("exit 1".to_owned()), 1024), Err(Failure::Exit));
    assert_eq!(system.read(&shell("head -c 5000 /dev/zero".to_owned()), 100), Err(Failure::Oversize));
    assert_eq!(System { timeout: Duration::from_millis(300), ..System::default() }.read(&shell("sleep 20".to_owned()), 100), Err(Failure::Timeout));
}

// ---------- the tools never see the API keys of the assistant ----------

const KEYS: [&str; 3] = ["DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"];
const KEPT: [&str; 6] = ["WAYLAND_DISPLAY", "DISPLAY", "XDG_RUNTIME_DIR", "XAUTHORITY", "HOME", "PATH"];

/// A runner whose command starts with the keys and the session variables set, as if the process had them.
fn with_secrets() -> System {
    System {
        inherited: vec![
            ("DEEPSEEK_API_KEY", "sk-deepseek-fixture"), ("ANTHROPIC_API_KEY", "sk-ant-fixture"), ("OPENAI_API_KEY", "sk-openai-fixture"),
            ("WAYLAND_DISPLAY", "wayland-fixture"), ("DISPLAY", ":99"), ("XDG_RUNTIME_DIR", "/run/user/fixture"),
            ("XAUTHORITY", "/tmp/xauth-fixture"), ("HOME", "/home/fixture"), ("PATH", "/usr/bin:/bin"),
        ],
        ..System::default()
    }
}

fn assert_session_kept_and_keys_gone(env: &str, who: &str) {
    for key in KEYS {
        assert!(!env.contains(key), "{who}: {key} reached the tool");
    }
    for name in KEPT {
        assert!(env.lines().any(|line| line.starts_with(&format!("{name}="))), "{who}: {name} must still reach the tool: {env}");
    }
    for secret in ["sk-deepseek-fixture", "sk-ant-fixture", "sk-openai-fixture"] {
        assert!(!env.contains(secret), "{who}: a key value reached the tool");
    }
}

#[test]
fn the_reader_runs_without_the_api_keys_and_keeps_the_session_variables() {
    let out = with_secrets().read(&shell("env".to_owned()), 64 * 1024).unwrap();
    assert_session_kept_and_keys_gone(&String::from_utf8(out).unwrap(), "reader");
}

#[test]
fn the_writer_runs_without_the_api_keys_and_keeps_the_session_variables() {
    let dir = scratch("env-write");
    let seen = dir.join("env");
    with_secrets().write(&shell(format!("cat >/dev/null; env > {}", seen.display())), b"x").unwrap();
    assert_session_kept_and_keys_gone(&std::fs::read_to_string(&seen).unwrap(), "writer");
    let _ = std::fs::remove_dir_all(dir);
}
