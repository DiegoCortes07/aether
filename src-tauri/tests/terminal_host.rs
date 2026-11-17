//! End-to-end checks of the persistent terminal host through the real launch path:
//! the client copies the built `agent-radar.exe` into a temporary base directory and
//! starts that copy with `--terminal-host`. Only the test-only `test-shell` program is
//! used; nothing touches the user's real terminal-host directory.
#![cfg(windows)]

use agent_radar_lib::terminal::base64;
use agent_radar_lib::terminal::client::{ClientConfig, TermEvent, TerminalClient};
use agent_radar_lib::terminal::protocol::{read_host_info, ExpectedOwner, HostInfo};
use agent_radar_lib::terminal::{host_file, ENV_ALLOW_TEST_SHELL, ENV_DIR, ENV_IDLE_MS, HOST_FLAG};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_agent-radar");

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
            ],
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(info) = self.host() {
            let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &info.pid.to_string()]).output();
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

fn pid_running(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Processes whose command line carries the marker (the query itself never matches it).
fn marker_processes(marker: &str) -> usize {
    let script = format!(
        "@(Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like ('*radar-gc' + '-{marker}*') }}).Count"
    );
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0)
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
    view.write_bytes(&id, b"echo first-view-%OS%\r").unwrap();
    wait_until("interactive output", Duration::from_secs(15), || output(&events, &id).contains("first-view-Windows_NT"));
    view.detach(&id).unwrap();
    drop(view);
    assert!(owner.list().unwrap().iter().any(|s| s.id == id && s.alive));
    // Independent controller remains usable while no view is attached.
    owner.write_bytes(&id, b"echo detached-control-%OS%\r").unwrap();
    wait_until("detached control", Duration::from_secs(10), || owner.tail(&id, 50).unwrap().iter().any(|l| l.contains("detached-control-Windows_NT")));
    events.lock().unwrap().clear();
    let sink = events.clone();
    let reopened = TerminalClient::existing(scratch.config(2_000), Arc::new(move |e| sink.lock().unwrap().push(e)));
    reopened.resize(&id, 100, 30).unwrap();
    reopened.attach(&id).unwrap();
    wait_until("reopened scrollback", Duration::from_secs(5), || snapshot(&events, &id).is_some());
    let replay = snapshot(&events, &id).unwrap();
    assert!(replay.contains("first-view-Windows_NT") && replay.contains("detached-control-Windows_NT"));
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

#[test]
fn sessions_survive_the_client_and_kill_ends_the_whole_tree() {
    let scratch = Scratch::new("life");
    let cwd = scratch.dir.to_string_lossy().to_string();
    let (a, a_events) = client(&scratch, 2_000);

    let programs = a.programs().unwrap();
    assert!(programs.iter().any(|p| p.id == "test-shell" && p.available), "{programs:?}");
    assert_eq!(a.spawn("powershell", &cwd, None, 80, 24).unwrap_err().code, "unknown_program");
    assert_eq!(a.spawn("test-shell", "\\\\server\\share", None, 80, 24).unwrap_err().code, "bad_cwd");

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
    a.write_bytes(&id, b"echo radar-%OS%\r").unwrap();
    // %OS% only expands if the shell really ran the command.
    // The client is attached and never answers cursor queries: the host must have
    // answered ConPTY's start-up query itself, or the console would stay blocked.
    wait_until("shell output", Duration::from_secs(15), || output(&a_events, &id).contains("radar-Windows_NT"));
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
    assert!(snapshot(&b_events, &id).unwrap().contains("radar-Windows_NT"), "scrollback kept across clients");

    let tail = b.tail(&id, 50).unwrap();
    assert!(tail.iter().any(|l| l.contains("radar-Windows_NT")), "{tail:?}");
    assert!(tail.iter().all(|l| !l.contains('\x1b')), "tail is plain text: {tail:?}");
    assert_eq!(b.shutdown_host().unwrap_err().code, "busy");

    // A grandchild: the shell starts cmd, which starts ping.
    let marker = uuid::Uuid::new_v4().simple().to_string();
    b.write_bytes(&id, format!("cmd /d /c \"ping -n 120 127.0.0.1 >nul & rem radar-gc-{marker}\"\r").as_bytes()).unwrap();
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
    assert!(after.iter().any(|l| l.contains("radar-Windows_NT")), "scrollback kept after exit: {after:?}");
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
    std::fs::write(shims.join("codex.cmd"), "@echo off\r\necho FAKECODEX-ARGS[%*]\r\nset /p msg=\r\necho FAKE-INPUT[%msg%]\r\nping -n 30 127.0.0.1 >nul\r\n").unwrap();
    let system32 = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string())).join("System32");
    let cfg = ClientConfig {
        exe: PathBuf::from(EXE),
        base_dir: scratch.dir.clone(),
        host_env: vec![
            (ENV_IDLE_MS.to_string(), "2000".to_string()),
            ("PATH".to_string(), format!("{};{}", shims.to_string_lossy(), system32.to_string_lossy())),
        ],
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
