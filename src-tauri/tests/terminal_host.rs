//! End-to-end checks of the persistent terminal host through the real launch path:
//! the client copies the built `aether-tui` (`aether-tui.exe` on Windows) into a temporary base directory and
//! starts that copy with `--terminal-host`. The test-only `test-shell` program (`cmd.exe`, or `/bin/sh` on Unix)
//! and fake agents are used; nothing touches the user's real terminal-host directory. On Linux the Bash and Zsh
//! consoles run with a temporary `HOME`, a fixed `PATH` and `skip_global_compinit=1` (Ubuntu's global zshrc otherwise asks a
//! question on machines with writable completion folders), so neither the machine's rc files nor its programs matter.

use agent_radar_lib::terminal::base64;
use agent_radar_lib::terminal::client::{ClientConfig, TermEvent, TerminalClient};
use agent_radar_lib::terminal::protocol::{read_host_info, ExpectedOwner, HostInfo};
use agent_radar_lib::terminal::trust::ENV_DISABLE_WRITES;
use agent_radar_lib::terminal::{host_file, ENV_ALLOW_TEST_SHELL, ENV_DIR, ENV_IDLE_MS, HOST_FLAG};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_aether-tui");

type Events = Arc<Mutex<Vec<TermEvent>>>;

/// Kills whatever a failed test left running and removes its directory.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("radar-term-it-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch { dir }
    }
    fn host(&self) -> Option<HostInfo> {
        read_host_info(&host_file(&self.dir))
    }
    fn config(&self, idle_ms: u64) -> ClientConfig {
        ClientConfig {
            exe: PathBuf::from(EXE),
            base_dir: self.dir.clone(),
            host_env: vec![
                (ENV_ALLOW_TEST_SHELL.to_string(), "1".to_string()),
                (ENV_IDLE_MS.to_string(), idle_ms.to_string()),
                (ENV_DISABLE_WRITES.to_string(), "1".to_string()),
            ],
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(info) = self.host() {
            let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &info.pid.to_string()]).output();
        }
        // A killed host does not take the programs it started with it: end the sessions first, then the host.
        #[cfg(unix)]
        if let Some(info) = self.host() {
            let sink: Arc<dyn Fn(TermEvent) + Send + Sync> = Arc::new(|_| {});
            let view = TerminalClient::existing(self.config(2_000), sink);
            for session in view.list().unwrap_or_default().iter().filter(|s| s.alive) {
                let _ = view.kill(&session.id);
            }
            unsafe { libc::kill(info.pid as i32, libc::SIGKILL) };
        }
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn client(scratch: &Scratch, idle_ms: u64) -> (TerminalClient, Events) {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let client = TerminalClient::new(scratch.config(idle_ms), Arc::new(move |e| sink.lock().unwrap().push(e)));
    (client, events)
}

fn wait_until(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Everything received for a session so far, decoded (snapshots included).
fn output(events: &Events, id: &str) -> String {
    let mut bytes = Vec::new();
    for e in events.lock().unwrap().iter() {
        if let TermEvent::Output { id: eid, data, .. } = e {
            if eid == id {
                bytes.extend(base64::decode(data).unwrap());
            }
        }
    }
    String::from_utf8_lossy(&bytes).to_string()
}

fn snapshot(events: &Events, id: &str) -> Option<String> {
    events.lock().unwrap().iter().find_map(|e| match e {
        TermEvent::Output { id: eid, data, snapshot: true } if eid == id => {
            Some(String::from_utf8_lossy(&base64::decode(data).unwrap()).to_string())
        }
        _ => None,
    })
}

#[cfg(windows)]
fn pid_running(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Alive: a zombie only waits for its parent to read its status, so it does not count as running.
#[cfg(unix)]
fn pid_running(pid: u32) -> bool {
    proc_state(pid).map_or(false, |(state, _)| state != 'Z')
}

/// The state letter and the parent of a process, from `/proc/<pid>/stat` (`pid (comm) state ppid ...`).
#[cfg(unix)]
fn proc_state(pid: u32) -> Option<(char, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
    Some((rest.next()?.chars().next()?, rest.next()?.parse().ok()?))
}

/// The processes of the machine, by pid.
#[cfg(unix)]
fn all_pids() -> Vec<u32> {
    std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// Zombies whose parent is `parent`: dead programs nobody reaped.
#[cfg(unix)]
fn zombies_of(parent: u32) -> usize {
    all_pids().into_iter().filter(|&pid| proc_state(pid).map_or(false, |(state, ppid)| state == 'Z' && ppid == parent)).count()
}

/// Processes whose command line carries the marker (the query itself never matches it).
#[cfg(windows)]
fn marker_processes(marker: &str) -> usize {
    let script = format!(
        "@(Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like ('*radar-gc' + '-{marker}*') }}).Count"
    );
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0)
}

/// Processes whose command line carries the marker (this test's own never does: the marker is joined at run time).
#[cfg(unix)]
fn marker_processes(marker: &str) -> usize {
    let needle = format!("radar-gc{}{marker}", '-');
    all_pids().into_iter().filter(|pid| {
        std::fs::read(format!("/proc/{pid}/cmdline")).map_or(false, |bytes| String::from_utf8_lossy(&bytes).contains(&needle))
    }).count()
}

/// What to type so the shell prints `{tag}-<something only a running shell can compute>`, and that text: an echoed command
/// line alone can never satisfy the wait.
fn compute(tag: &str) -> (String, String) {
    if cfg!(windows) {
        (format!("echo {tag}-%OS%\r"), format!("{tag}-Windows_NT"))
    } else {
        (format!("echo {tag}-$((6*7))\r"), format!("{tag}-42"))
    }
}

#[cfg(unix)]
#[test]
fn unix_resource_limits_preserve_exec_failure_status_and_parent_priority() {
    use std::os::unix::fs::PermissionsExt;

    let initial = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    for opt_out in [false, true] {
        let scratch = Scratch::new("unix-detached-priority");
        let invalid = scratch.dir.join("codex");
        std::fs::write(&invalid, "#!/this/aether-test-interpreter-does-not-exist\n").unwrap();
        std::fs::set_permissions(&invalid, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut config = scratch.config(60_000);
        let paths = std::env::join_paths([scratch.dir.as_path(), std::path::Path::new("/bin"), std::path::Path::new("/usr/bin")]).unwrap();
        config.host_env.extend([("PATH".into(), paths.into_string().unwrap()),
            ("AETHER_AGENT_NORMAL_PRIORITY".into(), if opt_out { "1" } else { "0" }.into())]);
        let client = TerminalClient::new(config, Arc::new(|_| {}));
        let cwd = scratch.dir.to_string_lossy();
        // portable-pty 0.9 closes fds above stderr just before exec, including Rust's
        // child-to-parent exec-error pipe. The failed handoff aborts, which portable-pty maps to exit code 1.
        let failed = client.spawn("codex", &cwd, None, 120, 24).unwrap().id;
        wait_until("invalid interpreter exit", Duration::from_secs(10), || {
            client.list().unwrap().iter().any(|s| s.id == failed && !s.alive)
        });
        let sessions = client.list().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, failed);
        assert_eq!(sessions[0].exit_code, Some(1));
        // The diagnostic comes from Rust's runtime rather than the payload and its wording can change.
        // Assert the public Spawned -> Exited transition and code, not the runtime's stderr text.
        let id = client.spawn("test-shell", &cwd, None, 120, 24).unwrap().id;
        client.write_bytes(&id, b"p=$(ps -o ni= -p $$); printf '\\nAETHER-NICE-%d\\n' \"$((p))\"; exit 0\r").unwrap();
        let expected = format!("AETHER-NICE-{}", if opt_out { initial } else { (initial + 10).min(19) });
        wait_until("shell priority and exit", Duration::from_secs(10), || {
            client.tail(&id, 20).unwrap().iter().any(|line| line.trim() == expected)
                && client.list().unwrap().iter().any(|s| s.id == id && s.exit_code == Some(0))
        });
        assert_eq!(unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }, initial);
        client.shutdown_host().unwrap();
    }
}

#[test]
fn resource_limits_are_visible_in_pty_payload_and_honor_opt_outs() {
    use agent_radar_lib::terminal::protocol::LaunchOptions;

    for (case, normal, disable_shim, cache, threads, explicit_target) in [
        ("defaults", "0", "0", "", None, None),
        ("opt-outs", "1", "1", "sccache", Some("7"), None),
        ("explicit-target", "1", "1", "sccache", Some("1"), Some("user-target")),
        ("standalone", "1", "0", "", None, None),
    ] {
        let scratch = Scratch::new(case);
        let host_exe = scratch.dir.join(format!("host{}", std::env::consts::EXE_SUFFIX));
        let companion = scratch.dir.join(format!("aether-worktrees{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(EXE, &host_exe).unwrap();
        // Only installation and PATH placement are exercised here; the CLI suite executes the aliases.
        if case != "standalone" {
            std::fs::write(&companion, b"synthetic companion").unwrap();
        }
        let checkout = scratch.dir.join("linked");
        let admin = scratch.dir.join("repo/.git/worktrees/linked");
        std::fs::create_dir_all(&checkout).unwrap();
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(checkout.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        std::fs::write(admin.join("gitdir"), format!("{}\n", checkout.join(".git").display())).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        let mut host = Command::new(&host_exe);
        host.arg(HOST_FLAG).env(ENV_DIR, &scratch.dir).env(ENV_ALLOW_TEST_SHELL, "1")
            .env("AETHER_AGENT_NORMAL_PRIORITY", normal).env("AETHER_DISABLE_BUILD_SHIM", disable_shim)
            .env("AETHER_CARGO_CACHE_MODE", cache);
        for (key, value) in [("RUST_TEST_THREADS", threads), ("CARGO_TARGET_DIR", explicit_target)] {
            match value {
                Some(value) => { host.env(key, value); }
                None => { host.env_remove(key); }
            }
        }
        // A concurrent test can fork while the host copy is open for writing, briefly retaining
        // that descriptor. Match the real detached client's bounded Linux ETXTBSY retry.
        #[cfg(unix)]
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut host = loop {
            match host.spawn() {
                #[cfg(unix)]
                Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                result => break result.unwrap(),
            }
        };
        wait_until("test host publication", Duration::from_secs(10), || scratch.host().is_some());
        let client = TerminalClient::existing(scratch.config(60_000), Arc::new(|_| {}));
        let options = LaunchOptions { shared_cargo_target: true, ..Default::default() };
        let id = if case == "standalone" {
            client.spawn("test-shell", &checkout.to_string_lossy(), None, 240, 24)
        } else {
            client.spawn_launch("test-shell", &checkout.to_string_lossy(), None, None, &options, 240, 24)
        }.unwrap().id;
        #[cfg(windows)]
        let probe = r#"powershell -NoProfile -Command "$p=$env:PATH.Split(';')[0]; $s=Test-Path (Join-Path $p '.aether-build-shims'); $t=Split-Path ($env:CARGO_TARGET_DIR+'x') -Leaf; 'LIMITS-'+$s+'-'+$env:RUST_TEST_THREADS+'-'+$t+'-'+(Get-Process -Id $PID).PriorityClass""#;
        #[cfg(unix)]
        let probe = r#"s=False; test -f "${PATH%%:*}/.aether-build-shims" && s=True; p=$(ps -o ni= -p $$); printf '\nLIMITS-%s-%s-%sx-%d\n' "$s" "$RUST_TEST_THREADS" "${CARGO_TARGET_DIR##*/}" "$((p))""#;
        client.write_bytes(&id, format!("{probe}\r").as_bytes()).unwrap();
        let target = match case { "defaults" => "repo.aether-target", "explicit-target" => "user-target", _ => "" };
        let expected = format!("LIMITS-{}-{}-{target}x-{}", if disable_shim == "0" && case != "standalone" { "True" } else { "False" },
            threads.unwrap_or(""), if cfg!(windows) { if normal == "0" { "BelowNormal" } else { "Normal" } }
            else if normal == "0" { "10" } else { "0" });
        let start = Instant::now();
        loop {
            let tail = client.tail(&id, 30).unwrap();
            if tail.iter().any(|line| line.trim() == expected) { break; }
            assert!(start.elapsed() < Duration::from_secs(15), "{case}: expected {expected}, got {tail:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        client.write_bytes(&id, b"exit 7\r").unwrap();
        wait_until("probe shell exited", Duration::from_secs(10), || client.list().unwrap().iter().any(|s| s.id == id && s.exit_code == Some(7)));
        client.shutdown_host().unwrap();
        assert!(host.wait().unwrap().success());
    }
}

#[test]
fn interactive_view_detach_reopen_keeps_id_output_and_allows_detached_control_then_real_exit() {
    let scratch = Scratch::new("interactive-view");
    let (owner, _) = client(&scratch, 2_000);
    let id = owner.spawn("test-shell", &scratch.dir.to_string_lossy(), None, 80, 24).unwrap().id;
    let pid = scratch.host().unwrap().pid;
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let view = TerminalClient::existing(scratch.config(2_000), Arc::new(move |e| sink.lock().unwrap().push(e)));
    view.attach(&id).unwrap();
    view.write_bytes(&id, compute("first-view").0.as_bytes()).unwrap();
    wait_until("interactive output", Duration::from_secs(15), || output(&events, &id).contains(&compute("first-view").1));
    view.detach(&id).unwrap();
    drop(view);
    assert!(owner.list().unwrap().iter().any(|s| s.id == id && s.alive));
    // Independent controller remains usable while no view is attached.
    owner.write_bytes(&id, compute("detached-control").0.as_bytes()).unwrap();
    wait_until("detached control", Duration::from_secs(10), || owner.tail(&id, 50).unwrap().iter().any(|l| l.contains(&compute("detached-control").1)));
    events.lock().unwrap().clear();
    let sink = events.clone();
    let reopened = TerminalClient::existing(scratch.config(2_000), Arc::new(move |e| sink.lock().unwrap().push(e)));
    reopened.resize(&id, 100, 30).unwrap();
    reopened.attach(&id).unwrap();
    wait_until("reopened scrollback", Duration::from_secs(5), || snapshot(&events, &id).is_some());
    let replay = snapshot(&events, &id).unwrap();
    assert!(replay.contains(&compute("first-view").1) && replay.contains(&compute("detached-control").1));
    assert_eq!(scratch.host().unwrap().pid, pid);
    assert_eq!(owner.list().unwrap().len(), 1, "opening never spawns another session");
    reopened.write_bytes(&id, b"exit 7\r").unwrap();
    wait_until("real shell exit", Duration::from_secs(10), || events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Exit { id: eid, code: Some(7) } if eid == &id)));
    assert!(owner.list().unwrap().iter().any(|s| s.id == id && !s.alive && s.exit_code == Some(7)));
    reopened.detach(&id).unwrap();
    drop(reopened);
    owner.shutdown_host().unwrap();
    drop(owner);
}

/// bandeja S5: `write_if_screen` writes only while the screen is exactly the rows the caller saw; a screen that changed
/// is refused with `screen_changed` and nothing reaches the program.
#[test]
fn write_if_screen_writes_only_while_the_screen_is_the_one_seen() {
    let scratch = Scratch::new("write-if-screen");
    let (owner, events) = client(&scratch, 2_000);
    let id = owner.spawn("test-shell", &scratch.dir.to_string_lossy(), None, 80, 24).unwrap().id;
    owner.attach(&id).unwrap();
    // A settled screen: the same rows twice, half a second apart.
    let mut seen: Vec<String> = Vec::new();
    wait_until("the screen to settle", Duration::from_secs(30), || {
        let now = owner.screen(&id).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let settled = !now.is_empty() && now == seen;
        seen = now;
        settled
    });
    let mut changed = seen.clone();
    changed.push("Do you want to proceed?".into());
    let (refused, refused_shown) = compute("refused");
    assert_eq!(owner.write_if_screen(&id, refused.as_bytes(), &changed).unwrap_err().code, "screen_changed");
    let (sent, shown) = compute("sent");
    owner.write_if_screen(&id, sent.as_bytes(), &seen).unwrap();
    wait_until("the written line's output", Duration::from_secs(15), || output(&events, &id).contains(&shown));
    assert!(!output(&events, &id).contains(&refused_shown), "the refused write never reached the shell");
    assert_eq!(owner.write_if_screen(&id, refused.as_bytes(), &seen).unwrap_err().code, "screen_changed", "the echo moved the screen");
    owner.kill(&id).unwrap();
}

#[test]
fn sessions_survive_the_client_and_kill_ends_the_whole_tree() {
    let scratch = Scratch::new("life");
    let cwd = scratch.dir.to_string_lossy().to_string();
    let (a, a_events) = client(&scratch, 2_000);

    let programs = a.programs().unwrap();
    assert!(programs.iter().any(|p| p.id == "test-shell" && p.available), "{programs:?}");
    assert_eq!(a.spawn("powershell", &cwd, None, 80, 24).unwrap_err().code, "unknown_program");
    #[cfg(windows)]
    assert_eq!(a.spawn("test-shell", "\\\\server\\share", None, 80, 24).unwrap_err().code, "bad_cwd");
    // A folder that is not an absolute `/...` path (a Windows spelling, a relative or a missing one) is not a place to start in.
    #[cfg(unix)]
    for bad in ["server/share", "\\\\server\\share", "C:\\work", "", "/radar/definitely/missing"] {
        assert_eq!(a.spawn("test-shell", bad, None, 80, 24).unwrap_err().code, "bad_cwd", "{bad:?}");
    }

    let spawned = a.spawn("test-shell", &cwd, Some("radar test"), 100, 30).unwrap();
    assert!(spawned.linked_session_id.is_none());
    let id = spawned.id.clone();
    let host_pid = scratch.host().unwrap().pid;
    assert_eq!(a.host_pid(), Some(host_pid));
    assert!(
        std::fs::read_dir(scratch.dir.join("bin")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("agent-radar-host-")),
        "the host runs from a copy of the executable"
    );

    a.attach(&id).unwrap();
    wait_until("the first snapshot", Duration::from_secs(10), || snapshot(&a_events, &id).is_some());
    a.write_bytes(&id, b"echo radar-ping\r").unwrap();
    a.write_bytes(&id, compute("radar").0.as_bytes()).unwrap();
    // The computed text only appears if the shell really ran the command.
    // The client is attached and never answers cursor queries: the host must have
    // answered ConPTY's start-up query itself, or the console would stay blocked.
    wait_until("shell output", Duration::from_secs(15), || output(&a_events, &id).contains(&compute("radar").1));
    assert!(output(&a_events, &id).contains("radar-ping"));
    assert!(!output(&a_events, &id).contains("\x1b[6n"), "the start-up query never reaches clients");
    a.resize(&id, 120, 40).unwrap();
    assert_eq!(a.resize("no-such-session", 80, 24).unwrap_err().code, "not_found");
    wait_until("the spawn list event", Duration::from_secs(5), || {
        a_events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::List(l) if l.iter().any(|s| s.id == id && s.alive)))
    });

    // Closing Radar: the client goes away completely.
    drop(a);
    std::thread::sleep(Duration::from_millis(500));

    let (b, b_events) = client(&scratch, 2_000);
    let list = b.list().unwrap();
    let session = list.iter().find(|s| s.id == id).expect("session still listed");
    assert!(session.alive);
    assert_eq!((session.title.as_str(), session.program.as_str()), ("radar test", "test-shell"));
    assert_eq!(scratch.host().unwrap().pid, host_pid, "same host process");
    b.attach(&id).unwrap();
    wait_until("the reattach snapshot", Duration::from_secs(5), || snapshot(&b_events, &id).is_some());
    assert!(snapshot(&b_events, &id).unwrap().contains(&compute("radar").1), "scrollback kept across clients");

    let tail = b.tail(&id, 50).unwrap();
    assert!(tail.iter().any(|l| l.contains(&compute("radar").1)), "{tail:?}");
    assert!(tail.iter().all(|l| !l.contains('\x1b')), "tail is plain text: {tail:?}");
    assert_eq!(b.shutdown_host().unwrap_err().code, "busy");

    // A grandchild: the shell starts cmd, which starts ping (on Unix: the shell starts another sh, which starts sleep).
    let marker = uuid::Uuid::new_v4().simple().to_string();
    #[cfg(windows)]
    b.write_bytes(&id, format!("cmd /d /c \"ping -n 120 127.0.0.1 >nul & rem radar-gc-{marker}\"\r").as_bytes()).unwrap();
    #[cfg(unix)]
    b.write_bytes(&id, format!("sh -c 'sleep 120; : radar-gc-{marker}'\r").as_bytes()).unwrap();
    wait_until("the grandchild", Duration::from_secs(20), || marker_processes(&marker) >= 1);

    b.kill(&id).unwrap();
    wait_until("the exit event", Duration::from_secs(10), || {
        b_events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Exit { id: eid, .. } if *eid == id))
    });
    let code = b_events.lock().unwrap().iter().find_map(|e| match e {
        TermEvent::Exit { id: eid, code } if *eid == id => Some(*code),
        _ => None,
    });
    assert_eq!(code, Some(Some(1)));
    wait_until("the tree to be gone", Duration::from_secs(10), || marker_processes(&marker) == 0);

    let exited = b.list().unwrap().into_iter().find(|s| s.id == id).expect("exited sessions stay listed");
    assert!(!exited.alive);
    assert_eq!(exited.exit_code, Some(1));
    let after = b.tail(&id, 50).unwrap();
    assert!(after.iter().any(|l| l.contains(&compute("radar").1)), "scrollback kept after exit: {after:?}");
    assert_eq!(b.write_bytes(&id, b"x").unwrap_err().code, "exited");
    assert_eq!(b.kill(&id).unwrap_err().code, "exited");
    b.forget(&id).unwrap();
    assert!(b.list().unwrap().is_empty());

    // No session and no client: the host leaves after the (2 s) idle timeout.
    drop(b);
    wait_until("the idle host to exit", Duration::from_secs(15), || !pid_running(host_pid));
    assert!(scratch.host().is_none(), "host.json is removed on exit");
}

#[test]
fn list_reports_how_long_a_program_has_been_quiet() {
    let scratch = Scratch::new("idle");
    let cwd = scratch.dir.to_string_lossy().to_string();
    let (a, _events) = client(&scratch, 2_000);
    let id = a.spawn("test-shell", &cwd, None, 100, 30).unwrap().id;
    let idle = |a: &TerminalClient| a.list().unwrap().into_iter().find(|s| s.id == id).and_then(|s| s.idle_ms);
    // Output stops after the prompt: the reported quiet time keeps growing.
    wait_until("the quiet time to grow", Duration::from_secs(15), || idle(&a).map_or(false, |ms| ms >= 600));
    // New output resets it.
    a.write_bytes(&id, b"echo radar-wake\r").unwrap();
    wait_until("output to reset the quiet time", Duration::from_secs(15), || idle(&a).map_or(false, |ms| ms < 400));
    a.kill(&id).unwrap();
}

/// A Linux console: the user's shell (`bash` or `zsh`) started with a temporary `HOME` whose rc file prints a marker and sets a
/// recognisable prompt, a fixed `PATH` holding only a fake `claude`, and the host's own startup files for the wrappers.
#[cfg(unix)]
struct LinuxConsole {
    scratch: Scratch,
    cwd: String,
    config: ClientConfig,
}

#[cfg(unix)]
impl LinuxConsole {
    /// `None` when the shell is not installed on this machine (the test then says so and does nothing).
    fn new(shell: &str, no_profile: bool) -> Option<LinuxConsole> {
        let exe = ["/bin", "/usr/bin"].iter().map(|d| PathBuf::from(d).join(shell)).find(|p| p.is_file())?;
        let scratch = Scratch::new(&format!("console-{shell}"));
        let dir = scratch.dir.canonicalize().unwrap();
        let home = dir.join("home");
        let shims = dir.join("shims");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&shims).unwrap();
        // The user's own rc file: a marker, then a prompt nothing else prints.
        let (rc, prompt) = if shell == "bash" { (".bashrc", "PS1") } else { (".zshrc", "PROMPT") };
        std::fs::write(home.join(rc), format!("echo AETHER-USER-RC-LOADED-{shell}\n{prompt}='AETHER-READY> '\n")).unwrap();
        // A fake Claude: no real CLI is ever started.
        let claude = shims.join("claude");
        std::fs::write(&claude, "#!/bin/sh\necho \"FAKECLAUDE-ARGS[$*]\"\nsleep 4\nexit 3\n").unwrap();
        std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let mut host_env = vec![
            (ENV_IDLE_MS.to_string(), "2000".to_string()),
            ("PATH".to_string(), format!("{}:/usr/bin:/bin", shims.display())),
            ("HOME".to_string(), home.to_string_lossy().to_string()),
            ("SHELL".to_string(), exe.to_string_lossy().to_string()),
            // Ubuntu's /etc/zsh/zshrc runs `compinit`, which stops at a y/n question when the machine has a group- or
            // world-writable `fpath` folder (as on CI runners): nobody answers it here, so the console never got its prompt.
            // This is the switch that file documents to skip that call; Bash ignores it.
            ("skip_global_compinit".to_string(), "1".to_string()),
        ];
        if no_profile {
            host_env.push(("AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE".to_string(), "1".to_string()));
        }
        let config = ClientConfig { exe: PathBuf::from(EXE), base_dir: scratch.dir.clone(), host_env };
        Some(LinuxConsole { cwd: dir.to_string_lossy().to_string(), scratch, config })
    }

    fn client(&self) -> (TerminalClient, Events) {
        let events: Events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        (TerminalClient::new(self.config.clone(), Arc::new(move |e| sink.lock().unwrap().push(e))), events)
    }
}

/// The console of `shell` starts, loads the user's rc (unless told not to), wraps `claude` so its run is marked and
/// detected, and keeps the marks byte for byte as the PowerShell prelude writes them.
#[cfg(unix)]
fn a_linux_console_loads_the_users_rc_and_reports_the_agent_it_runs(shell: &str, no_profile: bool) {
    let Some(console) = LinuxConsole::new(shell, no_profile) else {
        eprintln!("SKIP: {shell} is not installed on this machine");
        return;
    };
    let (client, events) = console.client();
    let programs = client.programs().unwrap();
    assert!(programs.iter().any(|p| p.id == "shell" && p.available && !p.can_resume), "{programs:?}");
    let spawned = client.spawn("shell", &console.cwd, Some("consola"), 120, 30).unwrap();
    assert!(spawned.linked_session_id.is_none());
    let id = spawned.id.clone();
    client.attach(&id).unwrap();
    let info = |c: &TerminalClient| c.list().unwrap().into_iter().find(|s| s.id == id).unwrap();
    let (ask, ready) = compute("shell-ready");
    if no_profile {
        // No rc is read, so the prompt is the shell's own: ask the shell for something only it can compute.
        std::thread::sleep(Duration::from_millis(500));
        client.write_bytes(&id, ask.as_bytes()).unwrap();
        wait_until("the shell to answer", Duration::from_secs(30), || output(&events, &id).contains(&ready));
        assert!(!output(&events, &id).contains("AETHER-USER-RC-LOADED"), "AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE=1 skips the user's rc");
        assert!(!output(&events, &id).contains("AETHER-READY> "));
    } else {
        wait_until("the user's rc to be loaded", Duration::from_secs(30), || {
            let seen = output(&events, &id);
            seen.contains(&format!("AETHER-USER-RC-LOADED-{shell}")) && seen.contains("AETHER-READY> ")
        });
    }
    assert!(info(&client).agents.is_empty());
    assert_eq!(client.link(&id, "too-early").unwrap_err().code, "not_found", "nothing runs yet");

    // Typing the agent's name starts the wrapper, which marks the run: the host learns of it, and where.
    client.write_bytes(&id, b"claude --one two\r").unwrap();
    wait_until("the fake Claude output", Duration::from_secs(30), || output(&events, &id).contains("FAKECLAUDE-ARGS[--one two]"));
    wait_until("the run to be reported", Duration::from_secs(15), || info(&client).agents.iter().any(|r| r.agent == "claude" && r.ended_ms.is_none()));
    let run = info(&client).agents.into_iter().find(|r| r.agent == "claude").unwrap();
    assert_eq!(run.cwd, console.cwd);
    assert!(run.session_id.is_none());
    assert!(info(&client).linked_session_id.is_none(), "not linked until Radar matches it");
    client.link(&id, "radar-session-1").unwrap();
    assert_eq!(info(&client).linked_session_id.as_deref(), Some("radar-session-1"));
    assert_eq!(client.link(&id, "second").unwrap_err().code, "not_found", "one session per run");
    let owner = ExpectedOwner { session_id: "radar-session-1".into(), run_id: run.run_id };
    let wrong = ExpectedOwner { session_id: owner.session_id.clone(), run_id: Some("wrong-run".into()) };
    assert_eq!(client.write_guarded(&id, &base64::encode(b"must-not-arrive"), &wrong).unwrap_err().code, "not_found");

    // The run ends with the agent (its status 3 is kept by the wrapper, not shown to the host), and the link ends with it.
    wait_until("the run to end", Duration::from_secs(30), || info(&client).agents.iter().all(|r| r.ended_ms.is_some()));
    assert!(info(&client).linked_session_id.is_none());
    assert_eq!(info(&client).agents[0].session_id.as_deref(), Some("radar-session-1"), "the history keeps who it was");
    assert_eq!(client.write_guarded(&id, &base64::encode(b"stale-must-not-arrive\r"), &owner).unwrap_err().code, "not_found");
    // The marks reached the stream exactly as the PowerShell prelude writes them: the detector has no Unix branch.
    // The host learns of a mark when it reads it and sends the output a few milliseconds later: wait for the bytes.
    let (start_mark, end_mark) = (format!("\x1b]0;radar|start|claude|{}\x07", console.cwd), "\x1b]0;radar|end|claude\x07");
    wait_until("both marks to reach the client", Duration::from_secs(10), || output(&events, &id).contains(&start_mark) && output(&events, &id).contains(end_mark));
    let (raw, shown) = compute("raw-write");
    client.write_bytes(&id, raw.as_bytes()).unwrap();
    wait_until("raw write after run", Duration::from_secs(15), || output(&events, &id).contains(&shown));
    assert!(!output(&events, &id).contains("must-not-arrive"));
    client.kill(&id).unwrap();
}

#[cfg(unix)]
#[test]
fn a_bash_console_loads_the_users_bashrc_and_reports_the_agent_it_runs() {
    a_linux_console_loads_the_users_rc_and_reports_the_agent_it_runs("bash", false);
}

#[cfg(unix)]
#[test]
fn a_zsh_console_loads_the_users_zshrc_and_reports_the_agent_it_runs() {
    a_linux_console_loads_the_users_rc_and_reports_the_agent_it_runs("zsh", false);
}

#[cfg(unix)]
#[test]
fn the_no_profile_switch_skips_the_users_rc_in_bash_and_zsh_but_keeps_the_wrappers() {
    for shell in ["bash", "zsh"] {
        a_linux_console_loads_the_users_rc_and_reports_the_agent_it_runs(shell, true);
    }
}

/// A console session outlives its client, comes back listed and with its scrollback, and killing it leaves no process of
/// the session behind, whatever job control put it in a group of its own, and no zombie.
#[cfg(unix)]
fn a_linux_console_survives_the_client_and_a_kill_leaves_nothing(shell: &str) {
    let Some(console) = LinuxConsole::new(shell, false) else {
        eprintln!("SKIP: {shell} is not installed on this machine");
        return;
    };
    let (a, a_events) = console.client();
    let id = a.spawn("shell", &console.cwd, Some("larga"), 120, 30).unwrap().id;
    let host_pid = console.scratch.host().unwrap().pid;
    a.attach(&id).unwrap();
    wait_until("the prompt", Duration::from_secs(30), || output(&a_events, &id).contains("AETHER-READY> "));
    // A background job (its own process group under job control) and a foreground one.
    let (background, foreground) = (uuid::Uuid::new_v4().simple().to_string(), uuid::Uuid::new_v4().simple().to_string());
    a.write_bytes(&id, format!("sh -c 'sleep 301; : radar-gc-{background}' &\r").as_bytes()).unwrap();
    a.write_bytes(&id, format!("sh -c 'sleep 300; : radar-gc-{foreground}'\r").as_bytes()).unwrap();
    wait_until("both jobs", Duration::from_secs(20), || marker_processes(&background) >= 1 && marker_processes(&foreground) >= 1);

    // Closing the TUI: the client goes away completely and the host keeps the session.
    drop(a);
    std::thread::sleep(Duration::from_millis(500));
    let (b, b_events) = console.client();
    let list = b.list().unwrap();
    let session = list.iter().find(|s| s.id == id).expect("the session is listed again");
    assert!(session.alive);
    assert_eq!((session.title.as_str(), session.program.as_str()), ("larga", "shell"));
    assert_eq!(console.scratch.host().unwrap().pid, host_pid, "the same host process");
    b.attach(&id).unwrap();
    wait_until("the reattach snapshot", Duration::from_secs(5), || snapshot(&b_events, &id).is_some());
    assert!(snapshot(&b_events, &id).unwrap().contains("AETHER-READY> "), "the scrollback came back");
    assert!(marker_processes(&foreground) >= 1 && marker_processes(&background) >= 1, "the jobs kept running while nobody watched");

    b.kill(&id).unwrap();
    wait_until("the exit event", Duration::from_secs(10), || b_events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Exit { id: eid, .. } if *eid == id)));
    wait_until("every process of the session to be gone", Duration::from_secs(10), || marker_processes(&foreground) == 0 && marker_processes(&background) == 0);
    assert_eq!(zombies_of(host_pid), 0, "no zombie of the host");
    b.forget(&id).unwrap();
    drop(b);
    wait_until("the idle host to exit", Duration::from_secs(15), || !pid_running(host_pid));
    // The reaper threads of `spawn_detached` collect the exited hosts on their own schedule.
    wait_until("the reaper threads to collect the exited hosts", Duration::from_secs(10), || zombies_of(std::process::id()) == 0);
}

#[cfg(unix)]
#[test]
fn a_bash_console_survives_the_client_and_a_kill_leaves_nothing() {
    a_linux_console_survives_the_client_and_a_kill_leaves_nothing("bash");
}

#[cfg(unix)]
#[test]
fn a_zsh_console_survives_the_client_and_a_kill_leaves_nothing() {
    a_linux_console_survives_the_client_and_a_kill_leaves_nothing("zsh");
}

#[cfg(windows)]
#[test]
fn a_console_reports_the_agents_run_inside_it_and_links_them_to_a_radar_session() {
    let scratch = Scratch::new("console");
    // A fake Claude shim: no real CLI is ever started.
    let shims = scratch.dir.join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    std::fs::write(shims.join("claude.cmd"), "@echo off\r\necho FAKECLAUDE-ARGS[%*]\r\nping -n 6 127.0.0.1 >nul\r\n").unwrap();
    let system32 = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string())).join("System32");
    let cfg = ClientConfig {
        exe: PathBuf::from(EXE),
        base_dir: scratch.dir.clone(),
        host_env: vec![
            (ENV_IDLE_MS.to_string(), "2000".to_string()),
            ("PATH".to_string(), format!("{};{}", shims.to_string_lossy(), system32.to_string_lossy())),
        ],
    };
    let mut cfg = cfg;
    cfg.host_env.push(("AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE".to_string(), "1".to_string()));
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let client = TerminalClient::new(cfg, Arc::new(move |e| sink.lock().unwrap().push(e)));
    let cwd = scratch.dir.to_string_lossy().to_string();

    let programs = client.programs().unwrap();
    assert!(programs.iter().any(|p| p.id == "shell" && p.available && !p.can_resume), "{programs:?}");
    assert_eq!(client.spawn_resume("shell", &cwd, None, Some("0c9e8f3a-1b2d-4e5f"), 80, 24).unwrap_err().code, "resume_unsupported");

    let spawned = client.spawn("shell", &cwd, Some("consola"), 120, 30).unwrap();
    assert!(spawned.linked_session_id.is_none());
    let id = spawned.id.clone();
    client.attach(&id).unwrap();
    let info = |c: &TerminalClient| c.list().unwrap().into_iter().find(|s| s.id == id).unwrap();
    wait_until("the PowerShell prompt", Duration::from_secs(30), || output(&events, &id).contains("PS "));
    assert!(info(&client).agents.is_empty());
    assert_eq!(client.link(&id, "too-early").unwrap_err().code, "not_found", "nothing runs yet");

    // Typing the agent's name starts it inside this console and the host learns about it.
    // PowerShell brings the machine PATH with it, where a real Claude may exist: put the shim first.
    client.write_bytes(&id, format!("$env:Path = '{};' + $env:Path\r", shims.to_string_lossy()).as_bytes()).unwrap();
    client.write_bytes(&id, b"claude --one two\r").unwrap();
    wait_until("the fake Claude output", Duration::from_secs(30), || output(&events, &id).contains("FAKECLAUDE-ARGS[--one two]"));
    wait_until("the run to be reported", Duration::from_secs(15), || info(&client).agents.iter().any(|r| r.agent == "claude" && r.ended_ms.is_none()));
    let run = info(&client).agents.into_iter().find(|r| r.agent == "claude").unwrap();
    assert_eq!(run.cwd.to_lowercase(), cwd.to_lowercase());
    assert!(run.session_id.is_none());
    assert!(info(&client).linked_session_id.is_none(), "not linked until Radar matches it");

    client.link(&id, "radar-session-1").unwrap();
    assert_eq!(info(&client).linked_session_id.as_deref(), Some("radar-session-1"));
    assert_eq!(client.link(&id, "second").unwrap_err().code, "not_found", "one session per run");
    let owner = ExpectedOwner { session_id: "radar-session-1".into(), run_id: run.run_id };
    client.write_guarded(&id, &base64::encode(b"\x1b"), &owner).unwrap();
    let wrong = ExpectedOwner { session_id: owner.session_id.clone(), run_id: Some("wrong-run".into()) };
    assert_eq!(client.write_guarded(&id, &base64::encode(b"must-not-arrive"), &wrong).unwrap_err().code, "not_found");

    // When the agent exits, the link ends with it: the shell no longer runs that agent.
    wait_until("the run to end", Duration::from_secs(30), || info(&client).agents.iter().all(|r| r.ended_ms.is_some()));
    assert!(info(&client).linked_session_id.is_none());
    assert_eq!(info(&client).agents[0].session_id.as_deref(), Some("radar-session-1"), "the history keeps who it was");
    assert_eq!(client.write_guarded(&id, &base64::encode(b"stale-must-not-arrive\r"), &owner).unwrap_err().code, "not_found");
    client.write_bytes(&id, b"echo RAW-WRITE-OK\r").unwrap();
    wait_until("raw write after run", Duration::from_secs(15), || output(&events, &id).contains("RAW-WRITE-OK"));
    let seen = output(&events, &id);
    assert!(!seen.contains("must-not-arrive"));
    client.kill(&id).unwrap();
}

#[test]
fn a_second_host_start_reuses_the_running_one_and_strangers_are_refused() {
    let scratch = Scratch::new("single");
    let (a, _) = client(&scratch, 60_000);
    assert!(a.list().unwrap().is_empty());
    let info = scratch.host().unwrap();

    // Starting another host for the same directory exits at once and changes nothing.
    let status = Command::new(EXE).arg(HOST_FLAG).env(ENV_DIR, &scratch.dir).status().unwrap();
    assert!(status.success());
    assert_eq!(scratch.host().unwrap(), info);

    let (b, _) = client(&scratch, 60_000);
    assert!(b.list().unwrap().is_empty());
    assert_eq!(b.host_pid(), Some(info.pid));

    // Wrong token, a request before hello, or an oversize first frame: closed, no reply.
    let wrong = format!("{{\"rid\":1,\"op\":\"hello\",\"token\":\"{}\"}}\n", "0".repeat(64));
    let not_hello = format!("{{\"rid\":1,\"op\":\"list\",\"token\":\"{}\"}}\n", info.token);
    let oversize = format!("{}\n", " ".repeat(1024 * 1024 + 16));
    for frame in [wrong, not_hello, oversize] {
        assert!(closed_without_reply(info.port, frame.as_bytes()), "frame starting {:?}", &frame[..20]);
    }
    let right = format!("{{\"rid\":1,\"op\":\"hello\",\"token\":\"{}\"}}\n", info.token);
    assert!(!closed_without_reply(info.port, right.as_bytes()), "the real token is accepted");

    a.shutdown_host().unwrap();
    wait_until("the host to exit", Duration::from_secs(10), || !pid_running(info.pid));
    assert!(scratch.host().is_none());
}

#[test]
fn rejected_dimensions_and_shutdown_do_not_accept_work() {
    use std::io::BufRead;
    use serde_json::{json, Value};
    let scratch = Scratch::new("reject");
    let (client, _) = client(&scratch, 60_000);
    assert!(client.list().unwrap().is_empty());
    let info = scratch.host().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
    let mut call = |v: Value| -> Value {
        writeln!(stream, "{v}").unwrap();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply.get("rid") == v.get("rid") { return reply; }
        }
    };
    assert_eq!(call(json!({"rid":1,"op":"hello","token":info.token}))["ok"], true);
    for (i, (cols, rows)) in [(json!(0),json!(24)), (json!("80"),json!(24)), (json!(80),json!(1001)), (json!(null),json!(24))].into_iter().enumerate() {
        let reply = call(json!({"rid": i+2, "op":"spawn", "program":"test-shell", "cwd":scratch.dir, "cols":cols, "rows":rows}));
        assert_eq!(reply["error"]["code"], "bad_request", "{reply}");
        assert!(client.list().unwrap().is_empty());
    }
    assert_eq!(call(json!({"rid":10,"op":"shutdown"}))["ok"], true);
    let reply = call(json!({"rid":11,"op":"spawn","program":"test-shell","cwd":scratch.dir,"cols":80,"rows":24}));
    assert_eq!(reply["ok"], false, "{reply}");
}

/// A host left running from another build of AETHER, idle: it says `hello` with a build that is not this one, steps down on
/// `shutdown` (closing its listener and its `host.json`, as the real host does) and records what it was asked.
fn idle_host_of_another_build(scratch: &Scratch) -> Arc<Mutex<Vec<String>>> {
    use std::io::BufRead;
    use serde_json::{json, Value};
    use agent_radar_lib::terminal::protocol::PROTOCOL_VERSION;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let info = HostInfo { pid: 4242, port: listener.local_addr().unwrap().port(), token: "ab".repeat(32), version: PROTOCOL_VERSION };
    agent_radar_lib::terminal::protocol::write_host_info(&host_file(&scratch.dir), &info).unwrap();
    let (ops, file) = (Arc::new(Mutex::new(Vec::<String>::new())), host_file(&scratch.dir));
    let record = ops.clone();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut writer = stream.try_clone().unwrap();
        for line in std::io::BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let request: Value = serde_json::from_str(&line).unwrap();
            let op = request["op"].as_str().unwrap_or_default().to_owned();
            record.lock().unwrap().push(op.clone());
            let result = if op == "hello" { json!({"pid": 4242, "version": PROTOCOL_VERSION, "build": "another-build"}) } else { Value::Null };
            writeln!(writer, "{}", json!({"rid": request["rid"], "ok": true, "result": result})).unwrap();
            if op == "shutdown" {
                let _ = std::fs::remove_file(&file);
                return; // drops the listener and the connection, like a host process that ends
            }
        }
    });
    ops
}

#[test]
fn an_idle_host_of_another_build_is_replaced_by_this_build_before_a_launch() {
    use agent_radar_lib::terminal::protocol::LaunchOptions;
    let scratch = Scratch::new("stale-host");
    let ops = idle_host_of_another_build(&scratch);
    let (client, _) = client(&scratch, 60_000);
    // The test program never starts the user's real Gentle Shell; an idle old host is replaced for any chosen launch.
    let options = LaunchOptions { model: Some("antigravity/gemini-4-neon".into()), ..Default::default() };
    let started = client.spawn_launch("test-shell", &scratch.dir.to_string_lossy(), Some("t"), None, &options, 80, 24);
    // What this build's host answers about a model for the test program is its own business; it is never a stale refusal.
    if let Err(err) = &started { assert_ne!(err.code, "host_stale", "{err:?}"); }
    if let Ok(spawned) = &started { let _ = client.kill(&spawned.id); }
    assert_eq!(*ops.lock().unwrap(), ["hello", "shutdown"], "the old host was asked to step down and nothing else");
    let host = scratch.host().expect("this build's host wrote its host.json");
    assert_ne!(host.pid, 4242);
    assert!(pid_running(host.pid));
    assert_eq!(client.host_pid(), Some(host.pid), "the launch went to the new host");
}

#[test]
fn exit_prunes_oldest_without_removing_live_sessions() {
    let scratch = Scratch::new("cap");
    let (client, _) = client(&scratch, 60_000);
    let cwd = scratch.dir.to_string_lossy();
    let keep = client.spawn("test-shell", &cwd, None, 80, 24).unwrap().id;
    let mut ids = Vec::new();
    for _ in 0..18 {
        let id = client.spawn("test-shell", &cwd, None, 80, 24).unwrap().id;
        client.kill(&id).unwrap();
        wait_until("exit", Duration::from_secs(10), || client.list().unwrap().iter().any(|s| s.id == id && !s.alive));
        ids.push(id);
    }
    let list = client.list().unwrap();
    assert_eq!(list.iter().filter(|s| !s.alive).count(), 16);
    assert!(list.iter().any(|s| s.id == keep && s.alive));
    assert!(ids[..2].iter().all(|id| !list.iter().any(|s| &s.id == id)));
    assert!(ids[2..].iter().all(|id| list.iter().any(|s| &s.id == id)));
    client.kill(&keep).unwrap();
}

#[test]
fn more_than_eight_sessions_run_at_once_without_a_count_cap() {
    let scratch = Scratch::new("many");
    let (client, _) = client(&scratch, 60_000);
    let cwd = scratch.dir.to_string_lossy();
    let ids: Vec<String> = (0..10).map(|_| client.spawn("test-shell", &cwd, None, 80, 24).unwrap().id).collect();
    let list = client.list().unwrap();
    assert!(ids.iter().all(|id| list.iter().any(|s| &s.id == id && s.alive)));
    for id in &ids { client.kill(id).unwrap(); }
}

fn closed_without_reply(port: u16, frame: &[u8]) -> bool {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    let _ = stream.write_all(frame);
    let mut buf = [0u8; 64];
    match stream.read(&mut buf) {
        Ok(0) | Err(_) => true,
        Ok(_) => false,
    }
}

#[test]
fn cli_programs_start_from_the_host_path_and_resume_passes_only_a_validated_id() {
    use serde_json::{json, Value};
    use std::io::BufRead;
    let scratch = Scratch::new("cli");
    // A fake Codex shim on a PATH that has nothing else: no real CLI is ever started.
    let shims = scratch.dir.join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    #[cfg(windows)]
    let path = {
        std::fs::write(shims.join("codex.cmd"), "@echo off\r\necho FAKECODEX-ARGS[%*]\r\nset /p msg=\r\necho FAKE-INPUT[%msg%]\r\nping -n 30 127.0.0.1 >nul\r\n").unwrap();
        let system32 = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string())).join("System32");
        format!("{};{}", shims.to_string_lossy(), system32.to_string_lossy())
    };
    #[cfg(unix)]
    let path = {
        let codex = shims.join("codex");
        std::fs::write(&codex, "#!/bin/sh\necho \"FAKECODEX-ARGS[$*]\"\nread msg\necho \"FAKE-INPUT[$msg]\"\nsleep 30\n").unwrap();
        std::fs::set_permissions(&codex, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        format!("{}:/usr/bin:/bin", shims.to_string_lossy())
    };
    let cfg = ClientConfig {
        exe: PathBuf::from(EXE),
        base_dir: scratch.dir.clone(),
        host_env: vec![(ENV_IDLE_MS.to_string(), "2000".to_string()), (ENV_DISABLE_WRITES.to_string(), "1".to_string()), ("PATH".to_string(), path)],
    };
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let client = TerminalClient::new(cfg, Arc::new(move |e| sink.lock().unwrap().push(e)));
    let cwd = scratch.dir.to_string_lossy().to_string();

    let programs = client.programs().unwrap();
    let state = |id: &str| programs.iter().find(|p| p.id == id).map(|p| (p.available, p.can_resume)).unwrap();
    assert_eq!(state("codex"), (true, true), "{programs:?}");
    assert_eq!(state("claude"), (false, true));
    assert_eq!(state("opencode"), (false, true));
    assert!(!programs.iter().any(|p| p.id == "test-shell"), "the test shell stays off without its flag");
    assert_eq!(client.spawn("claude", &cwd, None, 80, 24).unwrap_err().code, "program_missing");

    // Nothing hostile reaches a command line, and nothing was started by those attempts.
    for bad in ["x & calc", "a|b|c|d|e|f|g", "%COMSPEC%1234", "--yolo-flag-1", "short", "id\r\nnext-line-x"] {
        let err = client.spawn_resume("codex", &cwd, None, Some(bad), 80, 24).unwrap_err();
        assert_eq!(err.code, "bad_resume", "{bad:?}");
    }
    assert!(client.list().unwrap().is_empty());

    // A valid id continues the session: the argv is `codex resume <id>` and the terminal is linked to it.
    let id = "0c9e8f3a-1b2d-4e5f-8a9b-123456789abc";
    let spawned = client.spawn_resume("codex", &cwd, Some("continuar"), Some(id), 100, 30).unwrap();
    assert_eq!(spawned.linked_session_id.as_deref(), Some(id));
    client.attach(&spawned.id).unwrap();
    wait_until("the fake codex output", Duration::from_secs(15), || output(&events, &spawned.id).contains(&format!("FAKECODEX-ARGS[resume {id}]")));
    let listed = client.list().unwrap();
    assert_eq!(listed.iter().find(|s| s.id == spawned.id).unwrap().linked_session_id.as_deref(), Some(id));

    // Without `resume` the CLI starts plain and no session is linked.
    let plain = client.spawn("codex", &cwd, None, 100, 30).unwrap();
    assert!(plain.linked_session_id.is_none());
    client.attach(&plain.id).unwrap();
    wait_until("the plain fake codex output", Duration::from_secs(15), || output(&events, &plain.id).contains("FAKECODEX-ARGS[]"));
    let snapshot = client.list().unwrap().into_iter().find(|s| s.id == plain.id).unwrap();
    let owner = agent_radar_lib::terminal::protocol::native_launch_owner(&snapshot).expect("host advertises a native launch owner");
    for wrong in [ExpectedOwner { run_id: Some("replaced".into()), ..owner.clone() },
        ExpectedOwner { session_id: "wrong".into(), ..owner.clone() },
        ExpectedOwner { run_id: None, ..owner.clone() }] {
        assert_eq!(client.write_guarded(&plain.id, &base64::encode(b"REJECTED\r"), &wrong).unwrap_err().code, "not_found");
    }
    client.write_guarded(&plain.id, &base64::encode(b"hello\r"), &owner).unwrap();
    wait_until("guarded native input", Duration::from_secs(15), || output(&events, &plain.id).contains("FAKE-INPUT[hello]"));
    assert!(!output(&events, &plain.id).contains("REJECTED"));
    let linked_owner = ExpectedOwner { session_id: id.into(), run_id: None };
    assert!(client.write_guarded(&spawned.id, &base64::encode(b"REJECTED\r"), &owner).is_err());
    client.write_guarded(&spawned.id, &base64::encode(b"linked\r"), &linked_owner).unwrap();
    wait_until("guarded linked input", Duration::from_secs(15), || output(&events, &spawned.id).contains("FAKE-INPUT[linked]"));
    client.kill(&plain.id).unwrap();
    wait_until("native exit", Duration::from_secs(10), || client.list().unwrap().iter().any(|s| s.id == plain.id && !s.alive));
    assert!(client.write_guarded(&plain.id, &base64::encode(b"REJECTED\r"), &owner).is_err());
    client.kill(&spawned.id).unwrap();

    // Raw protocol: resume must be a string; programs that cannot resume refuse it.
    let info = scratch.host().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
    let mut call = |v: Value| -> Value {
        writeln!(stream, "{v}").unwrap();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply.get("rid") == v.get("rid") { return reply; }
        }
    };
    assert_eq!(call(json!({"rid":1,"op":"hello","token":info.token}))["ok"], true);
    for (i, resume) in [json!(123), json!(["a"]), json!({"id": "x"}), json!(true)].into_iter().enumerate() {
        let reply = call(json!({"rid": i + 2, "op":"spawn", "program":"codex", "cwd":scratch.dir, "resume": resume}));
        assert_eq!(reply["error"]["code"], "bad_request", "{reply}");
    }
    let reply = call(json!({"rid":20,"op":"spawn","program":"codex","cwd":scratch.dir,"resume":"has space in it"}));
    assert_eq!(reply["error"]["code"], "bad_resume", "{reply}");
}

// ---------- reattaching after more output than the replay buffer holds ----------

/// A parser fed the way the TUI feeds its pane: a snapshot starts the screen over, output continues it.
fn screen_of(events: &Events, id: &str, cols: u16, rows: u16) -> vt100::Parser {
    screen_resized(events, id, cols, rows, None)
}

/// `screen_of` for a client whose pane was resized to `(after, cols, rows)` once `after` events had arrived.
fn screen_resized(events: &Events, id: &str, cols: u16, rows: u16, resize: Option<(usize, u16, u16)>) -> vt100::Parser {
    let side = |cells: u16| NonZeroU16::new(cells).unwrap();
    let (mut cols, mut rows) = (cols, rows);
    let mut parser = vt100::Parser::new(side(rows), side(cols), 5000);
    let events = events.lock().unwrap();
    for (i, e) in events.iter().enumerate() {
        if let Some((_, c, r)) = resize.filter(|(after, ..)| *after == i) {
            (cols, rows) = (c, r);
            parser.screen_mut().set_size(side(rows), side(cols));
        }
        if let TermEvent::Output { id: eid, data, snapshot } = e {
            if eid == id {
                if *snapshot {
                    parser = vt100::Parser::new(side(rows), side(cols), 5000);
                }
                parser.process(&base64::decode(data).unwrap());
            }
        }
    }
    // ConPTY repaints on a resize, so an event follows it; a pty with nothing running does not: the resize then comes last.
    if let Some((_, c, r)) = resize.filter(|(after, ..)| *after >= events.len()) {
        parser.screen_mut().set_size(side(r), side(c));
    }
    parser
}

fn snapshot_bytes(events: &Events, id: &str) -> Option<Vec<u8>> {
    events.lock().unwrap().iter().find_map(|e| match e {
        TermEvent::Output { id: eid, data, snapshot: true } if eid == id => Some(base64::decode(data).unwrap()),
        _ => None,
    })
}

/// Everything a user can tell apart: cells with their styles, the cursor, the active buffer and the input modes.
fn differences(want: &vt100::Screen, got: &vt100::Screen) -> Vec<String> {
    let mut out = Vec::new();
    let (rows, cols) = (want.size().0.get(), want.size().1.get());
    if want.size() != got.size() {
        return vec![format!("size {:?} != {:?}", want.size(), got.size())];
    }
    let cells = (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c))).filter(|&(r, c)| want.cell(r, c) != got.cell(r, c)).count();
    if cells > 0 {
        out.push(format!("{cells}/{} cells differ", rows as u32 * cols as u32));
    }
    let mut check = |name: &str, want: String, got: String| {
        if want != got {
            out.push(format!("{name}: continuous {want}, reattached {got}"));
        }
    };
    check("cursor", format!("{:?}", want.cursor_position()), format!("{:?}", got.cursor_position()));
    check("cursor hidden", want.hide_cursor().to_string(), got.hide_cursor().to_string());
    check("alternate screen", want.alternate_screen().to_string(), got.alternate_screen().to_string());
    check("bracketed paste", want.bracketed_paste().to_string(), got.bracketed_paste().to_string());
    check("application cursor", want.application_cursor().to_string(), got.application_cursor().to_string());
    check("mouse mode", format!("{:?}", want.mouse_protocol_mode()), format!("{:?}", got.mouse_protocol_mode()));
    check("mouse encoding", format!("{:?}", want.mouse_protocol_encoding()), format!("{:?}", got.mouse_protocol_encoding()));
    out
}

/// A POSIX shell script that behaves like a full-screen program (see the PowerShell one): the same header, alternate screen,
/// hidden cursor and modes, then 800 redraws of the interior, about 1.9 MiB, with no pacing (a pty does not merge them).
#[cfg(unix)]
fn full_screen_script() -> String {
    [
        r"printf '\033[?1049h\033[2J\033[H\033[36;1mLIVE MENU: STICKY HEADER\033[0m\033[2;1H\033[48;5;22mChoose 1 or 2.\033[0m Selected: TWO\033[?1h\033[?2004h\033[?1002h\033[?1006h\033[?25l'",
        r#"awk 'BEGIN { srand(12345); for (k = 0; k < 800; k++) { for (r = 4; r < 29; r++) { line = ""; for (c = 0; c < 88; c++) line = line sprintf("%c", 65 + int(rand() * 26)); printf "\033[%d;1H%s", r, line } } }'"#,
        r"printf '\033[30;1H\033[2KSTATUS=DONE\033[8;13H'",
    ]
    .join("\n")
}

/// A PowerShell script that behaves like a full-screen program: header, alternate screen, hidden cursor and the paste, cursor-key
/// and mouse modes, then redraws of its interior (paced like a real program, or the pseudo console merges them) until the host
/// has been sent about one and a half times what its replay buffer holds.
#[cfg(windows)]
fn full_screen_script() -> String {
    [
        "$e=[char]27",
        "$rng=New-Object System.Random 12345",
        "$frames=@()",
        "for($k=0;$k -lt 8;$k++){$sb=New-Object System.Text.StringBuilder;for($r=4;$r -lt 29;$r++){[void]$sb.Append(\"$e[$r;1H\");[void]$sb.Append((-join (1..88|ForEach-Object{[char](65+$rng.Next(26))})))};$frames+=$sb.ToString()}",
        "[Console]::Out.Write(\"$e[?1049h$e[2J$e[H$e[36;1mLIVE MENU: STICKY HEADER$e[0m$e[2;1H$e[48;5;22mChoose 1 or 2.$e[0m Selected: TWO$e[?1h$e[?2004h$e[?1002h$e[?1006h$e[?25l\")",
        "for($i=0;$i -lt 800;$i++){[Console]::Out.Write($frames[$i%8]);[Threading.Thread]::Sleep(12)}",
        "[Console]::Out.Write(\"$e[30;1H$e[2KSTATUS=DONE$e[8;13H\")",
    ]
    .join("\r\n")
}

/// A host with one 100x32 session whose full-screen program wrote more than 1 MiB while a client watched.
fn long_session(scratch: &Scratch) -> (TerminalClient, String, Events) {
    let (owner, events) = client(scratch, 20_000);
    let id = owner.spawn("test-shell", &scratch.dir.to_string_lossy(), None, 100, 32).unwrap().id;
    owner.attach(&id).unwrap();
    #[cfg(windows)]
    let (file, command) = {
        let file = scratch.dir.join("full-screen.ps1");
        let command = format!("powershell -NoProfile -ExecutionPolicy Bypass -File \"{}\"\r", file.display());
        (file, command)
    };
    #[cfg(unix)]
    let (file, command) = {
        let file = scratch.dir.join("full-screen.sh");
        let command = format!("sh '{}'\r", file.display());
        (file, command)
    };
    std::fs::write(&file, full_screen_script()).unwrap();
    owner.write_bytes(&id, command.as_bytes()).unwrap();
    wait_until("the program's output", Duration::from_secs(90), || output(&events, &id).contains("STATUS=DONE"));
    // Settled: nothing more arrives.
    let mut seen = 0;
    wait_until("the output to settle", Duration::from_secs(30), || {
        let now = output(&events, &id).len();
        std::thread::sleep(Duration::from_millis(500));
        let settled = now == seen;
        seen = now;
        settled
    });
    assert!(seen > 1024 * 1024, "the session must have written more than the replay buffer holds: {seen}");
    (owner, id, events)
}

fn reattach(scratch: &Scratch, id: &str) -> (TerminalClient, Events) {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let view = TerminalClient::existing(scratch.config(20_000), Arc::new(move |e| sink.lock().unwrap().push(e)));
    view.attach(id).unwrap();
    wait_until("the reattach snapshot", Duration::from_secs(10), || snapshot(&events, id).is_some());
    (view, events)
}

#[test]
fn a_late_attach_after_the_replay_buffer_wrapped_shows_the_screen_a_continuous_client_has() {
    let scratch = Scratch::new("wrapped");
    let (owner, id, continuous) = long_session(&scratch);
    let (view, late) = reattach(&scratch, &id);
    let replay = snapshot_bytes(&late, &id).unwrap();
    assert!(replay.len() <= 1024 * 1024, "the replay never outgrows the 1 MiB buffer: {}", replay.len());
    let want = screen_of(&continuous, &id, 100, 32);
    let got = screen_of(&late, &id, 100, 32);
    assert!(want.screen().alternate_screen() && want.screen().hide_cursor() && want.screen().bracketed_paste(), "the fixture really sets its modes");
    let diff = differences(want.screen(), got.screen());
    assert!(diff.is_empty(), "{diff:?}");
    assert!(got.screen().contents().contains("LIVE MENU: STICKY HEADER"));

    // The next output is applied in order, nothing lost and nothing twice, on both screens.
    let (next, shown) = compute("next");
    owner.write_bytes(&id, next.as_bytes()).unwrap();
    wait_until("the next output", Duration::from_secs(15), || {
        screen_of(&late, &id, 100, 32).screen().contents().contains(&shown)
            && screen_of(&continuous, &id, 100, 32).screen().contents().contains(&shown)
    });
    std::thread::sleep(Duration::from_millis(500));
    let diff = differences(screen_of(&continuous, &id, 100, 32).screen(), screen_of(&late, &id, 100, 32).screen());
    assert!(diff.is_empty(), "after the next output: {diff:?}");
    view.detach(&id).unwrap();
    drop(view);
    owner.kill(&id).unwrap();
}

#[test]
fn a_late_attach_after_a_resize_keeps_the_modes_of_the_program() {
    let scratch = Scratch::new("wrapped-resize");
    let (owner, id, continuous) = long_session(&scratch);
    let resized_after = continuous.lock().unwrap().len();
    owner.resize(&id, 120, 40).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let (view, late) = reattach(&scratch, &id);
    // The continuous client's own screen is resized when the host is, in sequence with its output.
    let want = screen_resized(&continuous, &id, 100, 32, Some((resized_after, 120, 40)));
    let got = screen_of(&late, &id, 120, 40);
    let diff = differences(want.screen(), got.screen());
    assert!(diff.is_empty(), "{diff:?}");
    assert!(got.screen().alternate_screen() && got.screen().hide_cursor() && got.screen().bracketed_paste());
    view.detach(&id).unwrap();
    drop(view);
    owner.kill(&id).unwrap();
}
