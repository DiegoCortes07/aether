//! The same orders, carried by processes of their own that are ended by force in the middle of what they do. What outlives
//! them is what outlives the real ones: what is on disk, and the terminals, which are the test's and are asked over the
//! loopback.
use super::super::worker::{self, Hands};
use super::*;
use crate::aether::{AetherEvent, HostAccess};
use crate::persistence::DB_FILE;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Child;
use std::sync::atomic::AtomicUsize;

/// Where a process of a test finds its terminals and its orders: a port and a folder.
const PLACE: &str = "AETHER_TEST_ORDERS_PLACE";
const LONG: Duration = Duration::from_secs(150);

#[derive(Serialize, Deserialize)]
enum Ask {
    /// `seen`: the events that the one who asks has already.
    List { seen: usize },
    Programs,
    Write { id: String, bytes: Vec<u8>, owner: ExpectedOwner },
    Kill { id: String },
    Tail { id: String, lines: usize },
    Open { program: String, cwd: String, title: String, options: LaunchOptions, resume: Option<String> },
}

/// The terminals as a process sees them.
struct Far { port: u16, store: Arc<EventStore>, seen: Mutex<usize> }

impl Far {
    fn ask<T: serde::de::DeserializeOwned>(&self, ask: &Ask) -> Result<T, TermError> {
        let (lost, mut answer) = (|_: std::io::Error| TermError::unavailable(), String::new());
        let mut line = TcpStream::connect(("127.0.0.1", self.port)).map_err(lost)?;
        writeln!(line, "{}", serde_json::to_string(ask).unwrap()).map_err(lost)?;
        BufReader::new(line).read_line(&mut answer).map_err(lost)?;
        let answer: Result<Value, TermError> = serde_json::from_str(&answer).map_err(|_| TermError::unavailable())?;
        Ok(serde_json::from_value(answer?).unwrap())
    }
}

impl Terminals for Far {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        let mut seen = self.seen.lock().unwrap();
        let (list, events): (_, Vec<AgentEvent>) = self.ask(&Ask::List { seen: *seen })?;
        *seen += events.len();
        for event in events { self.store.push(event); }
        self.store.note_mirror(MirrorProgress { live: true, behind: 0, last_ok_ms: Some(now_ms()) });
        Ok(list)
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.ask(&Ask::Programs) }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> { self.ask(&Ask::Write { id: id.into(), bytes: bytes.into(), owner: owner.clone() }) }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.ask(&Ask::Kill { id: id.into() }) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.ask(&Ask::Tail { id: id.into(), lines }) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.spawn_launch(program, cwd, title, &LaunchOptions::default()) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.ask(&Ask::Open { program: program.into(), cwd: cwd.into(), title: title.into(), options: options.clone(), resume: None })
    }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, resume: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.ask(&Ask::Open { program: program.into(), cwd: cwd.into(), title: title.into(), options: options.clone(), resume: Some(resume.into()) })
    }
    fn resumes(&self) -> bool { true }
}

/// Not a test of its own: what each process of the ones below does.
#[test]
#[ignore = "the tests of this file start it"]
fn carries_the_orders_of_a_test() {
    let Ok(place) = std::env::var(PLACE) else { return };
    let (port, root) = place.split_once(' ').unwrap();
    let (port, root) = (port.parse().unwrap(), Path::new(root));
    let code = worker::carry(&root.join("data"), |memory| {
        let store = Arc::new(EventStore::new(500));
        let far = Arc::new(Far { port, store: store.clone(), seen: Mutex::default() });
        far.list().unwrap();
        Hands { aether: engine_over(&store, Arc::<Reviewer>::default(), far, memory, root), ready: Box::new(|| true), observe: Box::new(|| {}), held: Box::new(()) }
    });
    std::process::exit(code);
}

/// When a process is ended by force.
#[derive(Clone, Copy, PartialEq)]
enum Moment {
    /// A terminal opened for it, and it has not heard so.
    Opened,
    /// An agent has its task, and it has not heard so.
    Told,
    /// What it runs to check the work is running.
    Checking,
    /// It asked the terminals for something this many times.
    Asked(usize),
}

/// The lives of a process that is started again each time it ends badly.
struct Lives { place: String, root: PathBuf, began: Instant, count: AtomicUsize, asked: AtomicUsize, moment: Mutex<Option<Moment>>, child: Mutex<Option<Child>> }

impl Lives {
    fn end(&self) {
        *self.moment.lock().unwrap() = None;
        if let Some(child) = &mut *self.child.lock().unwrap() { let _ = child.kill(); let _ = child.wait(); }
    }

    /// One life, ended by force at `moment`. What it wrote stays in a file of the folder of the test.
    fn live(&self, moment: Option<Moment>) -> (Option<i32>, Duration) {
        let (began, life) = (Instant::now(), self.count.fetch_add(1, Ordering::SeqCst) + 1);
        self.asked.store(0, Ordering::SeqCst);
        *self.moment.lock().unwrap() = moment;
        let log = std::fs::File::create(self.root.join(format!("life-{life}.log"))).unwrap();
        let name = format!("{}::carries_the_orders_of_a_test", module_path!().split_once("::").unwrap().1);
        let child = worker::hidden(&std::env::current_exe().unwrap()).args([name.as_str(), "--exact", "--ignored", "--nocapture"])
            .env(PLACE, &self.place).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap();
        *self.child.lock().unwrap() = Some(child);
        loop {
            let late = self.began.elapsed() > LONG;
            if late || *self.moment.lock().unwrap() == Some(Moment::Checking) && self.root.join("checking").exists() { self.end(); }
            assert!(!late, "it never ends; its last life said:\n{}", self.said(life));
            if let Some(status) = self.child.lock().unwrap().as_mut().unwrap().try_wait().unwrap() { return (status.code(), began.elapsed()); }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn said(&self, life: usize) -> String { std::fs::read_to_string(self.root.join(format!("life-{life}.log"))).unwrap_or_default() }
}

/// One question of a process to the terminals. It is ended before the answer leaves when its moment came.
fn answer(host: &Host, lives: &Lives, mut line: TcpStream) {
    let mut text = String::new();
    if BufReader::new(&line).read_line(&mut text).is_err() { return; }
    let Ok(ask) = serde_json::from_str::<Ask>(&text) else { return };
    fn told<T: Serialize>(answer: Result<T, TermError>) -> Result<Value, TermError> { answer.map(|what| json!(what)) }
    let answer = match &ask {
        Ask::List { seen } => told(host.list().map(|list| (list, host.store.snapshot()[*seen..].to_vec()))),
        Ask::Programs => told(host.programs()),
        Ask::Write { id, bytes, owner } => told(host.write_guarded(id, bytes, owner)),
        Ask::Kill { id } => told(host.kill(id)),
        Ask::Tail { id, lines } => told(host.tail(id, *lines)),
        Ask::Open { program, cwd, title, options, resume: None } => told(host.spawn_launch(program, cwd, title, options)),
        Ask::Open { program, cwd, title, options, resume: Some(session) } => told(host.spawn_resume(program, cwd, title, session, options)),
    };
    let asked = lives.asked.fetch_add(1, Ordering::SeqCst) + 1;
    let moment = *lives.moment.lock().unwrap();
    let came = match moment {
        Some(Moment::Opened) => matches!(ask, Ask::Open { .. }),
        Some(Moment::Told) => matches!(&ask, Ask::Write { bytes, .. } if bytes == b"\r"),
        Some(Moment::Asked(times)) => asked >= times,
        Some(Moment::Checking) | None => false,
    };
    if came { return lives.end(); }
    let _ = writeln!(line, "{}", serde_json::to_string(&answer).unwrap());
}

/// A stage whose orders are on disk.
fn on_disk(does: impl Fn(&Told) -> Does + Send + Sync + 'static) -> Stage {
    let temp = temp_repo();
    std::fs::create_dir(temp.root.join("data")).unwrap();
    let memory = Memory::open(&temp.root.join("data").join(DB_FILE)).unwrap();
    stage_over(temp, memory, does)
}

impl Stage {
    fn lives(&self) -> Arc<Lives> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let root = self.temp.root.clone();
        let lives = Arc::new(Lives {
            place: format!("{} {}", listener.local_addr().unwrap().port(), root.display()), root, began: Instant::now(),
            count: AtomicUsize::new(0), asked: AtomicUsize::new(0), moment: Mutex::default(), child: Mutex::default(),
        });
        let (host, asked) = (self.host.clone(), lives.clone());
        std::thread::spawn(move || for line in listener.incoming().flatten() {
            let (host, lives) = (host.clone(), asked.clone());
            std::thread::spawn(move || answer(&host, &lives, line));
        });
        lives
    }

    /// The chat of a window that opens now over the same data, and what it shows by itself.
    fn window(&self) -> (Arc<Aether>, Arc<Mutex<Vec<String>>>) {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let seen = shown.clone();
        let assistant = Arc::new(Assistant::new(self.store.clone(), self.reviewer.clone() as Arc<dyn Provider>, None, Limits::default()));
        assistant.set_terminals(self.host.clone());
        assistant.set_memory(Arc::new(Memory::open(&self.temp.root.join("data").join(DB_FILE)).unwrap()));
        let mut chat = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))),
            Arc::new(move |event| if let AetherEvent::Say { text, .. } = event { seen.lock().unwrap().push(text.clone()); }), Arc::new(workspace::SystemRunner), Duration::from_millis(1_500));
        Arc::get_mut(&mut chat).unwrap().host_access = HostAccess::Interactive;
        chat.bind_conversation("tui");
        (chat, shown)
    }

    /// Each agent was opened once and got its task once, and its work is in `branch` once.
    fn once(&self, lives: &Lives, id: &str, branch: &str, names: &[&str]) {
        let count = lives.count.load(Ordering::SeqCst);
        let all = || format!("{}\nafter {count} lives, the last one said:\n{}", self.story(id), lives.said(count));
        assert_eq!(self.order(id).status, Status::Done, "{}", all());
        assert_eq!((self.host.count("spawn"), self.host.count("resume"), self.host.count("kill")), (names.len(), 0, 0), "{}", all());
        assert!(self.host.seats.lock().unwrap().iter().all(|seat| seat.times == 1), "{}", all());
        let log = git(&self.temp.repo, &["log", "--format=%s", branch]);
        for name in names { assert_eq!(log.lines().filter(|line| *line == format!("feat: {name}")).count(), 1, "{log}\n{}", all()); }
    }
}

/// From what the user types to what they read when they open the window again. Meanwhile the process that carries the order
/// falls three times, each one where it cannot know whether what it had just asked for was done.
#[test]
fn an_order_typed_in_the_chat_arrives_once_though_its_process_is_ended_by_force() {
    let stage = on_disk(makes_its_file);
    let here = stage.temp.root.join("checking").to_string_lossy().replace('\\', "/");
    let recipe = json!({ "verify": { "full": [{ "run": ["git", "-c", format!("alias.w=!touch '{here}' && sleep 1 && test -f uno.txt && test -f dos.txt"), "w"] }] } });
    git(stage.project(&[(".aether/project.json", &recipe.to_string())]), &["branch", "develop"]);
    let (chat, _) = stage.window();
    stage.reviewer.says.lock().unwrap().push_back(json!({ "say": "", "calls": [{ "tool": "start_order", "args": { "repo": stage.temp.repo, "title": "Tienda", "agents": [
        { "title": "Buscador", "task": "Crea uno.txt" }, { "title": "Pagos", "task": "Crea dos.txt" },
    ] } }] }).to_string());
    let said = chat.say("En proj lanza dos agentes para el buscador y los pagos. Cuando terminen intégralos en develop y pasa las pruebas en este PC").unwrap().reply;
    assert!(said.contains("**En marcha: Tienda**"), "{said}");
    // The window is closed: from here on nobody but the process goes on with it.
    drop(chat);
    let id = stage.memory.orders_seen(0).unwrap().pop().unwrap().id;
    let (lives, mut moments) = (stage.lives(), VecDeque::from([Moment::Opened, Moment::Told, Moment::Checking]));
    assert_eq!(worker::keep(|| lives.live(moments.pop_front()), |_| {}), 0);
    assert_eq!((lives.count.load(Ordering::SeqCst), moments.len()), (4, 0), "{}", stage.story(&id));
    stage.once(&lives, &id, "develop", &["uno", "dos"]);
    assert_eq!(git(&stage.temp.repo, &["branch", "--show-current"]), "main", "the folder of the user stays where it was");
    // Whoever comes back finds how it ended in the conversation, and the window says it once.
    let (chat, shown) = stage.window();
    for _ in 0..3 { chat.orders_tick(); }
    let ends = |text: &String| text.starts_with("**Terminé: Tienda.**") && text.contains("`develop` quedó en");
    assert_eq!(chat.history().into_iter().map(|turn| turn.text).filter(ends).count(), 1, "{:?}", chat.history());
    assert_eq!(shown.lock().unwrap().iter().filter(|text| ends(text)).count(), 1, "{shown:?}");
}

#[test]
fn ended_by_force_again_and_again_it_still_arrives_once() {
    let stage = on_disk(makes_its_file);
    stage.checks(&["uno.txt", "dos.txt", "tres.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[]), hire("dos", &[]), hire("tres", &[0, 1])], main_branch());
    let (lives, mut moments) = (stage.lives(), [2, 4, 7, 11, 16, 22, 29, 37, 46].into_iter().map(Moment::Asked));
    assert_eq!(worker::keep(|| lives.live(moments.next()), |_| {}), 0);
    assert!(lives.count.load(Ordering::SeqCst) > 4, "it was ended a few times");
    stage.once(&lives, &id, "main", &["uno", "dos", "tres"]);
}

#[test]
fn of_two_processes_only_one_carries_them() {
    let out = Arc::new(AtomicBool::new(false));
    let waits = out.clone();
    let stage = on_disk(move |told| {
        while !waits.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(10)); }
        makes_its_file(told)
    });
    stage.checks(&["uno.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    let both = [stage.lives(), stage.lives()];
    let mut ends = std::thread::scope(|scope| {
        let all = both.each_ref().map(|lives| scope.spawn(move || lives.live(None).0));
        // The agent ends once one of them is gone: until then the other one has something to carry.
        while !all.iter().any(|one| one.is_finished()) { std::thread::sleep(Duration::from_millis(10)); }
        out.store(true, Ordering::SeqCst);
        all.map(|one| one.join().unwrap())
    });
    ends.sort();
    assert_eq!(ends, [Some(0), Some(worker::TAKEN)], "{}", stage.story(&id));
    stage.once(&both[0], &id, "main", &["uno"]);
}
