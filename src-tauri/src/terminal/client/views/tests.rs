use super::*;

const RUN: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";
const PID: u32 = 4242;

fn session(id: &str, run: Option<&str>) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: if run.is_some() { "cloud" } else { "shell" }.into(), title: id.into(), cwd: "C:\\w".into(),
        linked_session_id: run.map(|run| format!("cloud-{run}")), started_ms: 1, alive: true, exit_code: None, idle_ms: None,
        agents: vec![],
    }
}

/// A terminal host in a folder, with the lock and the `host.json` of a real one. It keeps its terminals, records what
/// they are asked and can stop answering.
struct Host {
    asked: Arc<Mutex<Vec<String>>>,
    sessions: Arc<Mutex<Vec<SessionInfo>>>,
    silent: Arc<AtomicBool>,
    _lock: InstanceLock,
}

impl Host {
    fn start(folder: &Path, sessions: Vec<SessionInfo>) -> Self {
        std::fs::create_dir_all(folder).unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let info = HostInfo {
            pid: PID, port: listener.local_addr().unwrap().port(), token: uuid::Uuid::new_v4().simple().to_string(), version: PROTOCOL_VERSION,
        };
        let lock = InstanceLock::acquire(&lock_name(folder)).unwrap().expect("no other host serves this folder");
        protocol::write_host_info(&host_file(folder), &info).unwrap();
        let host = Host { asked: Arc::default(), sessions: Arc::new(Mutex::new(sessions)), silent: Arc::default(), _lock: lock };
        let (asked, sessions, silent) = (host.asked.clone(), host.sessions.clone(), host.silent.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (asked, sessions, silent) = (asked.clone(), sessions.clone(), silent.clone());
                std::thread::spawn(move || serve(stream, &asked, &sessions, &silent));
            }
        });
        host
    }

    /// Every operation but the looks that come and go (`hello`, `list`).
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn serve(stream: TcpStream, asked: &Mutex<Vec<String>>, sessions: &Mutex<Vec<SessionInfo>>, silent: &AtomicBool) {
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    while let Ok(Some(frame)) = protocol::read_frame(&mut reader, protocol::MAX_FRAME) {
        let request: Value = serde_json::from_slice(&frame).unwrap();
        let (op, id) = (request["op"].as_str().unwrap(), request["id"].as_str());
        if !matches!(op, "hello" | "list") {
            asked.lock().unwrap().push(id.map_or_else(|| op.to_owned(), |id| format!("{op} {id}")));
        }
        if silent.load(Ordering::SeqCst) {
            continue;
        }
        let mut sessions = sessions.lock().unwrap();
        let reply = match (op, id) {
            ("hello", _) => Ok(json!({ "pid": PID, "version": PROTOCOL_VERSION, "build": "another-build" })),
            ("list", _) => Ok(json!(*sessions)),
            ("spawn", _) => {
                let view = session(&format!("view-{}", sessions.len() + 1), request["resume"].as_str());
                sessions.push(view.clone());
                Ok(json!({ "id": view.id, "linkedSessionId": view.linked_session_id }))
            }
            (_, Some(id)) if sessions.iter().any(|s| s.id == id) => Ok(json!({ "lines": [id] })),
            _ => Err(TermError::not_found()),
        };
        let mut lines = match reply {
            Ok(result) => json!({ "rid": request["rid"], "ok": true, "result": result }),
            Err(error) => json!({ "rid": request["rid"], "ok": false, "error": error }),
        }
        .to_string();
        lines.push('\n');
        if op == "attach" {
            lines.push_str(&format!("{}\n", json!({ "ev": "snapshot", "id": id, "data": "" })));
        }
        if writer.write_all(lines.as_bytes()).is_err() {
            return;
        }
    }
}

/// A state folder and an executable that is only a small file: trying to start a host would leave its copy in a `bin`.
struct Rig {
    base: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("radar-term-views-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("aether"), b"this build").unwrap();
        Rig { base }
    }

    fn config(&self) -> ClientConfig {
        ClientConfig { exe: self.base.join("aether"), base_dir: self.base.clone(), host_env: vec![] }
    }

    fn client(&self) -> TerminalClient {
        TerminalClient::new(self.config(), Arc::new(|_| {}))
    }

    fn view(&self, copy: &str) -> PathBuf {
        self.base.join("views").join(copy)
    }

    /// The folder of the view host of this executable.
    fn own(&self) -> PathBuf {
        let copy = PathBuf::from(host_copy(&self.base.join("aether")).unwrap());
        self.view(copy.file_stem().unwrap().to_str().unwrap())
    }

    fn started_nothing(&self) -> bool {
        !self.base.join("bin").exists() && !self.own().join("bin").exists()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn ids(client: &TerminalClient) -> Vec<String> {
    client.list().unwrap().into_iter().map(|s| s.id).collect()
}

fn open(client: &TerminalClient, run: &str) -> Result<String, TermError> {
    client.spawn_resume(protocol::PROGRAM_CLOUD, "C:\\w", Some("Claude @lab"), Some(run), 120, 30).map(|view| view.id)
}

#[test]
fn a_view_opens_beside_a_busy_host_of_another_build_and_each_terminal_is_asked_where_it_runs() {
    let rig = Rig::new();
    let shared = Host::start(&rig.base, vec![session("shell", None)]);
    let own = Host::start(&rig.own(), vec![]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let client = TerminalClient::new(rig.config(), Arc::new(move |event| sink.lock().unwrap().push(event)));

    let view = open(&client, RUN).unwrap();
    assert_eq!(own.asked(), ["spawn"]);
    assert!(shared.asked().is_empty(), "it is neither asked to open the view nor to exit: {:?}", shared.asked());
    assert_eq!(ids(&client), ["shell", view.as_str()]);

    for id in [view.as_str(), "shell"] {
        assert_eq!(client.session(id).unwrap().id, id);
        client.attach(id).unwrap();
        client.resize(id, 80, 24).unwrap();
        client.write_bytes(id, b"x").unwrap();
        assert_eq!(client.screen(id).unwrap(), [id]);
        assert_eq!(client.tail(id, 5).unwrap(), [id]);
        client.detach(id).unwrap();
        client.kill(id).unwrap();
        client.forget(id).unwrap();
    }
    let all = |id: &str| ["attach", "resize", "write", "screen", "tail", "detach", "kill", "forget"].map(|op| format!("{op} {id}")).to_vec();
    assert_eq!(own.asked()[1..], all(&view));
    assert_eq!(shared.asked(), all("shell"));
    // What a view draws reaches the same place as any other terminal.
    let drawn = |id: &str| events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Output { id: of, .. } if of == id));
    let start = Instant::now();
    while !(drawn(&view) && drawn("shell")) {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", events.lock().unwrap());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rig.started_nothing());

    client.close();
    assert_eq!(client.session(&view).unwrap_err().code, "disconnected");
}

#[test]
fn a_run_has_one_view_wherever_it_is_open() {
    let rig = Rig::new();
    // Views that an Aether of another build left: in a host of its own, and in the shared one.
    let shared = Host::start(&rig.base, vec![session("older", Some(OTHER))]);
    let old = Host::start(&rig.view("agent-radar-host-00000000000a"), vec![session("old", Some(RUN))]);
    let own = Host::start(&rig.own(), vec![]);
    let client = rig.client();
    assert_eq!(open(&client, RUN).unwrap(), "old");
    assert_eq!(open(&client, OTHER).unwrap(), "older");
    assert!(own.asked().is_empty());

    old.sessions.lock().unwrap()[0].alive = false;
    shared.sessions.lock().unwrap()[0].cwd = "C:\\another".into();
    let fresh = [RUN, OTHER].map(|run| open(&client, run).unwrap());
    assert_eq!(fresh, ["view-1", "view-2"], "neither one that ended nor one of another folder is reused");
    assert_eq!([RUN, OTHER].map(|run| open(&client, run).unwrap()), fresh);
    assert_eq!(own.asked(), ["spawn", "spawn"]);
    assert!(old.asked().is_empty() && shared.asked().is_empty());
}

#[test]
fn views_alone_start_no_shared_host() {
    let rig = Rig::new();
    let own = Host::start(&rig.own(), vec![session("view", Some(RUN))]);
    let client = rig.client();
    assert!(client.running());
    assert_eq!(ids(&client), ["view"]);
    client.kill("view").unwrap();
    assert_eq!(own.asked(), ["kill view"]);
    assert_eq!(open(&client, OTHER).unwrap(), "view-2");
    assert!(rig.started_nothing());
}

#[test]
fn a_client_of_existing_hosts_reaches_a_view_and_starts_none() {
    let rig = Rig::new();
    let client = TerminalClient::existing(rig.config(), Arc::new(|_| {}));
    assert!(!client.running());
    assert_eq!(open(&client, RUN).unwrap_err().code, "unavailable");
    assert!(!rig.base.join("views").exists() && rig.started_nothing());
    let own = Host::start(&rig.own(), vec![session("view", Some(RUN))]);
    assert!(client.running());
    assert_eq!(client.session("view").unwrap().id, "view");
    client.attach("view").unwrap();
    assert_eq!(own.asked(), ["attach view"]);
}

#[test]
fn a_view_host_that_does_not_answer_keeps_its_rows_and_hides_no_other_terminal() {
    let rig = Rig::new();
    let _shared = Host::start(&rig.base, vec![session("shell", None)]);
    let own = Host::start(&rig.own(), vec![session("view", Some(RUN))]);
    let client = rig.client();
    assert_eq!(ids(&client), ["shell", "view"]);
    own.silent.store(true, Ordering::SeqCst);
    assert_eq!(ids(&client), ["shell", "view"], "not to answer is not to have ended");
    assert_eq!(client.session("shell").unwrap().id, "shell");
    // One that had never heard of them: the view is out of reach, not missing, and the shell is where it was.
    let client = rig.client();
    let err = client.session("view").unwrap_err();
    assert!(err.link_interrupted(), "{err}");
    assert_eq!(client.session("shell").unwrap().id, "shell");
    assert!(client.running());
}

#[test]
fn a_view_host_that_died_is_looked_at_once() {
    let rig = Rig::new();
    let _shared = Host::start(&rig.base, vec![session("shell", None)]);
    let folder = rig.view("agent-radar-host-00000000000d");
    std::fs::create_dir_all(&folder).unwrap();
    // Something else has its port now: it accepts and never answers.
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let info = HostInfo { pid: PID, port: port.local_addr().unwrap().port(), token: "cd".repeat(32), version: PROTOCOL_VERSION };
    protocol::write_host_info(&host_file(&folder), &info).unwrap();
    let client = rig.client();
    let start = Instant::now();
    for _ in 0..10 {
        assert_eq!(ids(&client), ["shell"]);
    }
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    // Its folder is of use again as soon as a host starts there.
    let _host = Host::start(&folder, vec![session("view", Some(RUN))]);
    assert_eq!(ids(&client), ["shell", "view"]);
}

#[test]
fn opening_a_view_removes_what_older_executables_left_and_spares_their_open_views() {
    let rig = Rig::new();
    let _own = Host::start(&rig.own(), vec![]);
    let live = rig.view("agent-radar-host-00000000000a");
    let _old = Host::start(&live, vec![session("old", Some(OTHER))]);
    let (left, notes) = (rig.view("agent-radar-host-00000000000b"), rig.view("notes"));
    for folder in [&left, &notes] {
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(folder.join("bin").join("copy"), b"x").unwrap();
    }
    let client = rig.client();
    open(&client, RUN).unwrap();
    assert!(!left.exists(), "its host is gone, and the copy of its executable with it");
    assert!(live.exists() && notes.exists() && rig.own().exists());
    assert_eq!(ids(&client).len(), 2);
}
