//! Run with `cargo test --lib mission_latency -- --ignored --nocapture --test-threads=1`.
//! The real console queue, turn thread, mission grouping and TUI loop, but no provider, process launch or Git.
use super::*;
use crate::aether::{console_queue, merge_activity, Aether, ConsoleEvent, ConsoleMessage};
use std::cell::Cell;
use std::sync::Mutex;

const STEPS: usize = 20;
const PERIOD: Duration = Duration::from_millis(165);

struct Fixture {
    radar: Arc<Aether>,
    grouping: Mutex<Vec<Duration>>,
    tx: console_queue::Sender,
    sent: Sender<(String, Instant)>,
    request: &'static str,
    question: AtomicBool,
    calls: Mutex<Vec<String>>,
}

impl Fixture {
    fn emit(&self, label: &str, event: AetherEvent) {
        let emitted_at = Instant::now();
        self.sent.send((label.into(), emitted_at)).unwrap();
        self.tx.send(ConsoleMessage::Event(ConsoleEvent { event, emitted_at, argument: None, call: None, duration_ms: None })).unwrap();
    }
}

impl chat::Engine for Fixture {
    fn mission_project_groups(&self) -> Vec<(String, String)> {
        let at = Instant::now();
        let groups = self.radar.mission_project_groups();
        self.grouping.lock().unwrap().push(at.elapsed());
        groups
    }
    fn question_expires(&self) -> Option<u64> {
        self.question.load(Ordering::SeqCst).then(|| crate::collector::now_ms() + 60_000)
    }
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.calls.lock().unwrap().push(text.into());
        if text == self.request {
            self.question.store(true, Ordering::SeqCst);
            self.emit("ConfirmProbe", AetherEvent::Confirm {
                title: "ConfirmProbe".into(), what: text.into(), parts: vec![], question: String::new(),
                danger: vec![], expires_at: self.question_expires().unwrap(),
            });
            return Ok(());
        }
        assert_eq!(text, "sí");
        assert!(self.question.swap(false, Ordering::SeqCst));
        for i in 0..STEPS {
            std::thread::sleep(PERIOD);
            let label = format!("Step{i:02}");
            if self.request == "merge branches" {
                self.sent.send((label.clone(), Instant::now())).unwrap();
                self.tx.send(ConsoleMessage::Merge(merge_activity::Update {
                    project: "fixture".into(), title: "Merge".into(), detail: label, phase: merge_activity::Phase::Running,
                })).unwrap();
            } else {
                self.emit(&label, AetherEvent::ToolStart { tool: "dispatch_mission".into(), summary: label.clone() });
            }
        }
        std::thread::sleep(PERIOD);
        self.emit("DoneProbe", AetherEvent::Say { text: "DoneProbe".into(), is_final: true });
        Ok(())
    }
    fn cancel(&self) {}
}

#[test]
#[ignore = "measurement: checks visibility and order, not wall-clock performance"]
fn chat_under_operation() {
    for request in ["idle", "dispatch mission", "merge branches"] {
        measure(request);
    }
}

fn measure(request: &'static str) {
    interface::set(interface::Interface::Rail);
    let store = Arc::new(EventStore::new(STORE_CAP));
    fleet(5, STORE_CAP, crate::collector::now_ms()).into_iter().for_each(|e| store.push(e));
    let assistant = crate::assistant::Assistant::new(store.clone(), Arc::new(crate::tui::tests::Silent), None, Default::default());
    let radar = Aether::new(Arc::new(assistant), Arc::new(crate::monitor::Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    let (tx, rx) = console_queue::channel();
    let (sent, events) = channel();
    let engine = Arc::new(Fixture { radar, tx, sent, request, grouping: Default::default(), calls: Default::default(), question: false.into() });
    let mut panel = Panel::new(engine.clone(), channel().1).seeded(&conversation(100));
    panel.set_console_events(rx);
    let mut script = VecDeque::from([press(KeyCode::Char('i'), KeyModifiers::NONE)]);
    let idle = request == "idle";
    if !idle {
        script.extend([Event::Paste(request.into()), press(KeyCode::Enter, KeyModifiers::NONE)]);
    }

    let (confirm, done, typing) = (Cell::new(None), Cell::new(false), Cell::new(None::<(char, Instant)>));
    let keys = RefCell::new(Vec::new());
    let mut latencies = Vec::new();
    let mut pending = VecDeque::new();
    let observe = |buffer: &ratatui::buffer::Buffer| {
        let now = Instant::now();
        pending.extend(events.try_iter());
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        if let Some((ch, ready)) = typing.get() {
            if text.contains(ch) {
                keys.borrow_mut().push(now - ready);
                typing.set(None);
            }
        }
        while let Some((label, at)) = pending.front() {
            if !text.contains(label) { break; }
            if label == "ConfirmProbe" {
                // The card can paint before the originating turn returns. Only its live
                // countdown means the panel will accept the answer instead of queuing it.
                if !text.contains("caduca en ") { break; }
                confirm.set(Some(now));
            }
            if label == "DoneProbe" { done.set(true); }
            latencies.push(now - *at);
            pending.pop_front();
        }
    };
    let mut terminal = Terminal::new(Spy { inner: TestBackend::new(SCREEN.0, SCREEN.1), observe }).unwrap();
    let start = Instant::now();
    let mut active = None;
    let source = |wait: Duration| {
        if start.elapsed() > Duration::from_secs(12) || (keys.borrow().len() == STEPS && (idle || done.get())) {
            return Ok(Some(scripted_quit()));
        }
        if wait.is_zero() { return Ok(None); }
        if let Some(event) = script.pop_front() { return Ok(Some(event)); }
        if active.is_none() {
            if !idle && confirm.get().is_none() {
                std::thread::sleep(wait);
                return Ok(None);
            }
            active = Some(Instant::now());
            if !idle { return Ok(Some(press(KeyCode::Char('y'), KeyModifiers::NONE))); }
        }
        let i = keys.borrow().len();
        if i < STEPS && typing.get().is_none() {
            let ready = active.unwrap() + Duration::from_millis(100 + i as u64 * 157);
            std::thread::sleep(wait.min(ready.saturating_duration_since(Instant::now())));
            if Instant::now() >= ready {
                let ch = char::from_u32('Ж' as u32 + i as u32).unwrap();
                typing.set(Some((ch, ready)));
                return Ok(Some(press(KeyCode::Char(ch), KeyModifiers::NONE)));
            }
        } else {
            std::thread::sleep(wait);
        }
        Ok(None)
    };
    let mirror = |last: Option<&FeedKey>| Some(Mirror {
        key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: last.is_none().then(|| store.snapshot()),
    });
    let board = Board { motion: motion::Clock::live(), ..Board::default() };
    run_loop_hosted(&mut terminal, source, || None, mirror, Some(panel), || {}, || {}, board, crate::terminal::client::ClientConfig::for_app()).unwrap();
    drop(terminal);
    assert_eq!(keys.borrow().len(), STEPS, "{request}");
    println!("[{request}] input {} · grouping {}", summary(keys.into_inner()), summary(engine.grouping.lock().unwrap().clone()));
    if !idle {
        assert_eq!(*engine.calls.lock().unwrap(), [request, "sí"]);
        assert_eq!(latencies.len(), STEPS + 2, "{request}: unseen {:?}", pending.front());
        println!("[{request}] confirm {:?} · result {:?} · progress {}", latencies[0], latencies[STEPS + 1], summary(latencies[1..=STEPS].to_vec()));
    }
}
