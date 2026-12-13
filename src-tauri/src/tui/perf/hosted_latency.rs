//! Opt-in Windows measurement. All host state and all ConPTY children belong to this run.
use super::*;
use crate::terminal::{self, base64, client::{ClientConfig, TermEvent, TerminalClient}, protocol::PROGRAM_TEST_SHELL};
use std::{cell::Cell, process::{Child, Command}, thread, time::Duration};

const ROUNDS: usize = 24;
const GAP: Duration = Duration::from_millis(95);

type Timings = std::collections::BTreeMap<&'static str, Vec<Duration>>;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TIMES: std::sync::Mutex<Timings> = std::sync::Mutex::new(Timings::new());

pub(in crate::tui) struct Timer(&'static str, Instant);

pub(in crate::tui) fn timer(name: &'static str) -> Option<Timer> {
    ACTIVE.load(Ordering::Relaxed).then(|| Timer(name, Instant::now()))
}

impl Drop for Timer {
    fn drop(&mut self) {
        let elapsed = self.1.elapsed();
        TIMES.lock().unwrap().entry(self.0).or_default().push(elapsed);
    }
}

// Run the host in a separate copy of this test executable. Its idle exit must never exit the test runner.
#[test]
#[ignore = "child of hosted_latency::measure only"]
fn private_host() {
    let Some(path) = std::env::var_os("AETHER_MEASURE_NEW_DIR") else { return };
    assert_eq!(terminal::base_dir(), std::path::PathBuf::from(path));
    std::fs::create_dir(terminal::base_dir()).unwrap();
    assert_eq!(terminal::host::main(), 0);
}

struct Fixture {
    child: Child,
    config: ClientConfig,
    client: TerminalClient,
    ids: Vec<String>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for id in &self.ids {
            let _ = self.client.kill(id);
        }
        self.client.close();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.config.base_dir);
    }
}

type Output = std::sync::mpsc::Receiver<(Instant, String, Vec<u8>)>;

fn start(count: usize) -> (Fixture, Output) {
    let base = std::env::temp_dir().join(format!("aether-latency-{}", uuid::Uuid::new_v4()));
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "tui::perf::hosted_latency::private_host"])
        .env("AETHER_MEASURE_NEW_DIR", &base)
        .env(terminal::ENV_DIR, &base)
        .env(terminal::ENV_ALLOW_TEST_SHELL, "1")
        .env(terminal::ENV_SHELL_NO_PROFILE, "1")
        .env("AETHER_DISABLE_BUILD_SHIM", "1")
        .spawn().unwrap();
    let config = ClientConfig { exe: base.join("unused"), base_dir: base.clone(), host_env: vec![] };
    let (send, output) = channel();
    let client = TerminalClient::existing(config.clone(), Arc::new(move |event| {
        if let TermEvent::Output { id, data, .. } = event {
            let _ = send.send((Instant::now(), id, base64::decode(&data).unwrap()));
        }
    }));
    let mut host = Fixture { child, config, client, ids: vec![] };
    let until = Instant::now() + Duration::from_secs(15);
    while !terminal::host_file(&base).exists() {
        assert!(host.child.try_wait().unwrap().is_none() && Instant::now() < until, "no private host");
        thread::sleep(Duration::from_millis(20));
    }
    // Generate scrollback before attaching. ReadKey consumes single keystrokes without waiting for Enter.
    // Repeat the last echo for slow frames and number every line so each child keeps producing real traffic.
    for n in 0..count {
        let id = host.client.spawn(PROGRAM_TEST_SHELL, &base.to_string_lossy(), Some(&format!("load-{n}")), 200, 49).unwrap().id;
        host.ids.push(id.clone());
        host.client.attach(&id).unwrap();
        let cmd = format!(r#"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoLogo -NoProfile -NonInteractive -Command "$k='-'; $s='r'*100; for ($i=0;$i -lt 11000;$i++) {{[Console]::WriteLine([string]$i+$s)}}; while ($true) {{if ([Console]::KeyAvailable) {{$k=[Console]::ReadKey($true).KeyChar}}; [Console]::WriteLine('NODE'+{n}+'@'+$k+'@'+$i++); [Threading.Thread]::Sleep(16)}}"#);
        host.client.write_bytes(&id, format!("{cmd}\r").as_bytes()).unwrap();
    }
    let mut ready = HashSet::new();
    let until = Instant::now() + Duration::from_secs(60);
    while ready.len() < count {
        let (_, id, bytes) = output.recv_timeout(until.saturating_duration_since(Instant::now())).expect("no agent output");
        if String::from_utf8_lossy(&bytes).contains("@-@") {
            ready.insert(id);
        }
    }
    (host, output)
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Open(usize), Echo(char), Chat, Type(char), Back, Cycle(usize),
}

impl Action {
    fn visible(self, buffer: &ratatui::buffer::Buffer) -> bool {
        let has = |s: String| buffer.content().chunks_exact(SCREEN.0 as usize).any(|row| {
            row.windows(s.len()).any(|cells| cells.iter().zip(s.chars()).all(|(cell, ch)| cell.symbol().starts_with(ch)))
        });
        match self {
            Self::Open(n) | Self::Cycle(n) => has(format!("NODE{n}@")),
            Self::Echo(c) => has(format!("@{c}@")),
            Self::Chat => Interaction::Chat.visible(buffer),
            Self::Type(c) => Interaction::TypeAttached(c).visible(buffer),
            Self::Back => Interaction::Terminal.visible(buffer) && !Interaction::Chat.visible(buffer),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Echo(_) => "echo",
            Self::Chat => "to-chat",
            Self::Type(_) => "type",
            Self::Back => "to-pane",
            Self::Cycle(_) => "cycle",
        }
    }
}

fn report(count: usize, label: &str, mut times: Vec<Duration>) {
    if times.is_empty() { return; }
    times.sort_unstable();
    let ms = |p: usize| times[(times.len() * p).div_ceil(100) - 1].as_secs_f64() * 1e3;
    println!("[hosted {count}] {label:12} n={:3} p50={:.2} p95={:.2} max={:.2} ms", times.len(), ms(50usize), ms(95), ms(100));
}

#[test]
#[ignore = "spawns private Windows ConPTYs and measures visible frames"]
fn measure() {
    interface::set(interface::Interface::Rail);
    let counts = std::env::var("AETHER_PERF_COUNTS").unwrap_or_else(|_| "1,3,5".into());
    for count in counts.split(',').map(|n| n.parse().unwrap()) {
        assert!(matches!(count, 1 | 3 | 5));
        run(count);
    }
}

fn run(count: usize) {
    let (host, output) = start(count);
    let now = crate::collector::now_ms();
    let mut board = Board::default();
    board.sync_hosted(host.client.list().unwrap(), now);
    let nodes: Vec<_> = board.switchable().iter().map(|s| host.ids.iter().position(|id| id == &s.id).unwrap()).collect();
    assert_eq!(nodes.len(), count);
    let store = EventStore::new(STORE_CAP);
    fleet(count, STORE_CAP, now).into_iter().for_each(|event| store.push(event));
    let generation = AtomicU64::new(1);
    let stop = AtomicBool::new(false);
    let (tx, rx) = channel();
    let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
    let hud = hud_model("observador conectado", &[], None, now);

    let plain = |ch| press(KeyCode::Char(ch), KeyModifiers::NONE);
    let ctrl = |ch| press(KeyCode::Char(ch), KeyModifiers::CONTROL);
    let mut script = VecDeque::from([
        (ctrl('1'), None),
        (press(KeyCode::Enter, KeyModifiers::NONE), Some(Action::Open(nodes[0]))),
    ]);
    for i in 0..ROUNDS {
        let echo = (b'a' + i as u8) as char;
        let text = char::from_u32('Ж' as u32 + i as u32).unwrap();
        script.extend([
            (plain(echo), Some(Action::Echo(echo))),
            (ctrl('b'), None),
            (plain('c'), Some(Action::Chat)),
            (plain(text), Some(Action::Type(text))),
            (ctrl('b'), Some(Action::Back)),
        ]);
        if count > 1 {
            script.extend([(ctrl('b'), None), (plain('n'), Some(Action::Cycle(nodes[(i + 1) % count])))]);
        }
    }
    let pending = Cell::new(None::<(Action, Instant, Instant)>);
    let samples = RefCell::new(Vec::new());
    let observe = |buffer: &ratatui::buffer::Buffer| {
        let end = Instant::now();
        if let Some((action, start, read)) = pending.get() {
            if action.visible(buffer) {
                samples.borrow_mut().push((action, start, read, end));
                pending.set(None);
            }
        }
    };
    let mut terminal = Terminal::new(Spy { inner: TestBackend::new(SCREEN.0, SCREEN.1), observe }).unwrap();
    let deadline = Instant::now() + Duration::from_secs(150);
    let mut ready = Instant::now() + GAP;
    let mut waiting = false;
    let source = |wait: Duration| {
        if Instant::now() >= deadline || (script.is_empty() && pending.get().is_none()) {
            return Ok(Some(scripted_quit()));
        }
        if let Some((_, _, read)) = pending.get() {
            if read.elapsed() > Duration::from_secs(8) { return Ok(Some(scripted_quit())); }
            waiting = true;
            thread::sleep(wait);
            return Ok(None);
        }
        if waiting {
            ready = samples.borrow().last().unwrap().3 + GAP;
            waiting = false;
        }
        thread::sleep(wait.min(ready.saturating_duration_since(Instant::now())));
        let read = Instant::now();
        if read < ready { return Ok(None); }
        let (event, action) = script.pop_front().unwrap();
        pending.set(action.map(|a| (a, ready, read)));
        ready = read + GAP;
        Ok(Some(event))
    };
    ACTIVE.store(true, Ordering::Relaxed);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = STORE_CAP / count;
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                for agent in 0..count { store.push(step(agent, n, crate::collector::now_ms())); }
                generation.fetch_add(1, Ordering::SeqCst);
                let _ = tx.send(AetherEvent::SayDelta { text: format!("frase {n} de la respuesta ") });
                n += 1;
                thread::sleep(Duration::from_millis(100));
            }
        });
        let mirror = |last: Option<&FeedKey>| {
            let key = [generation.load(Ordering::SeqCst), 0, 0];
            let events = (last != Some(&key)).then(|| store.snapshot());
            Some(Mirror { key, coverage: Coverage::Live, offset_min: 0, events })
        };
        let result = run_loop_hosted(&mut terminal, source, || Some(hud.clone()), mirror, Some(panel), || {}, || {}, board, host.config.clone());
        stop.store(true, Ordering::Relaxed);
        result.unwrap();
    });
    ACTIVE.store(false, Ordering::Relaxed);
    for (label, times) in std::mem::take(&mut *TIMES.lock().unwrap()) {
        report(count, label, times);
    }
    if pending.get().is_some() || !script.is_empty() {
        let lines = terminal.backend().inner.buffer().content().chunks_exact(SCREEN.0 as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>()).collect::<Vec<_>>();
        panic!("missing {:?}; remaining={}; frame:\n{}", pending.get(), script.len(), lines.join("\n"));
    }
    drop(terminal);
    let samples = samples.into_inner();
    let events: Vec<_> = output.try_iter().collect();
    let mut trips = Vec::new();
    let mut rest = Vec::new();
    let mut overhead = Vec::new();
    let mut seen = HashSet::new();
    let mut revisits = Vec::new();
    for &(action, ready, read, end) in &samples {
        if let Action::Open(node) | Action::Cycle(node) = action {
            if !seen.insert(node) { revisits.push(end - ready); }
        }
        if let Action::Echo(ch) = action {
            let marker = format!("@{ch}@");
            let when = events.iter().find(|(at, _, bytes)| *at >= ready && bytes.windows(3).any(|w| w == marker.as_bytes())).unwrap().0;
            trips.push(when - ready);
            rest.push(end.saturating_duration_since(when));
            // Per sample, not a sum or difference of percentiles. The independent tap can lag the UI.
            overhead.push((read - ready) + end.saturating_duration_since(when));
        }
    }
    report(count, "host-tap", trips);
    report(count, "after-tap", rest);
    report(count, "queue+paint", overhead);
    report(count, "revisit", revisits);
    for label in ["open", "echo", "to-chat", "type", "to-pane", "cycle"] {
        let matching = samples.iter().filter(|(a, ..)| a.name() == label);
        report(count, label, matching.clone().map(|(_, start, _, end)| *end - *start).collect());
        report(count, &format!("{label}/queue"), matching.map(|(_, start, read, _)| *read - *start).collect());
    }
}
