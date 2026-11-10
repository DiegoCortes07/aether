use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::HostStatus;
use crate::observer::mirror::transport::{query, Query};
use crate::observer::protocol::Session;
use crate::observer::server::serve;
use crate::observer::windows_pipe::PipeStream;
use crate::store::EventStore;
use crate::usage::UsageStore;
use std::io;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::thread::{scope, sleep, ScopedJoinHandle};
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(10);
/// The documented stop bound plus scheduling slack.
const STOP_BOUND: Duration = Duration::from_millis(3 * 500 + 50 + 500);

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("mirror-client-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn event(ts: u64) -> AgentEvent { AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart) }

/// Real `serve` over in-memory stores on a unique local pipe.
struct Fixture { events: EventStore, usage: UsageStore, stop: AtomicBool, label: String }
impl Fixture {
    fn new() -> Self {
        Self { events: EventStore::new(512), usage: UsageStore::new(), stop: AtomicBool::new(false), label: label() }
    }
    /// Runs the server in a scoped thread, waits until it listens, and always stops and joins it.
    fn run<R>(&self, body: impl FnOnce(&Self, &ScopedJoinHandle<'_, io::Result<()>>) -> R) -> R {
        struct StopOnDrop<'a>(&'a AtomicBool); // a panicking body must not leave the server running
        impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
        scope(|s| {
            let server = s.spawn(|| serve(&self.label, Duration::from_secs(3), &self.events, &self.usage,
                || HostStatus { capture_enabled: true }, &self.stop));
            let _stop = StopOnDrop(&self.stop);
            let started = Instant::now();
            while query(&self.label, Query::Status, Duration::from_secs(2)).is_err() {
                assert!(started.elapsed() < WAIT, "server never listened");
                sleep(Duration::from_millis(10));
            }
            let result = body(self, &server);
            self.stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            result
        })
    }
}

#[derive(Default)]
struct Probe { events: Mutex<Vec<AgentEvent>>, log: Mutex<Vec<&'static str>>, reports: Mutex<Vec<Report>> }
impl Probe {
    fn start(self: &Arc<Self>, label: &str) -> Client {
        let (d, c, r) = (self.clone(), self.clone(), self.clone());
        Client::start(label.to_owned(),
            Arc::new(move |e| { d.log.lock().unwrap().push("event"); d.events.lock().unwrap().push(e); }),
            Arc::new(move || c.log.lock().unwrap().push("clear")),
            Arc::new(move |report| r.reports.lock().unwrap().push(*report)))
    }
    fn timestamps(&self) -> Vec<u64> { self.events.lock().unwrap().iter().map(|e| e.ts).collect() }
    fn last_report(&self) -> Option<Report> { self.reports.lock().unwrap().last().copied() }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) -> Duration {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        sleep(Duration::from_millis(5));
    }
    started.elapsed()
}

#[test]
fn events_pushed_to_the_observer_arrive_in_order_and_each_poll_reports() {
    let (f, probe) = (Fixture::new(), Arc::new(Probe::default()));
    f.run(|f, _| {
        let client = probe.start(&f.label);
        for ts in 1..=3 { f.events.push(event(ts)); }
        wait_until("first events", || probe.timestamps() == [1, 2, 3]);
        f.events.push(event(4));
        wait_until("a later event", || probe.timestamps() == [1, 2, 3, 4]);
        client.join().unwrap();
    });
    let report = probe.last_report().unwrap();
    assert!(matches!(report.status, Status::Live { .. }), "{:?}", report.status);
    assert_eq!(report.counters.events_applied, 4);
    assert_eq!(report.consecutive_failures, 0);
    assert!(report.last_ok_at_ms.is_some());
    assert!(!probe.log.lock().unwrap().contains(&"clear"));
}

#[test]
fn a_backlog_beyond_two_pages_drains_without_waiting_the_interval() {
    let (f, probe) = (Fixture::new(), Arc::new(Probe::default()));
    f.run(|f, _| {
        for ts in 1..=300 { f.events.push(event(ts)); }
        let client = probe.start(&f.label);
        let took = wait_until("the backlog", || probe.events.lock().unwrap().len() == 300);
        println!("300-event backlog drained in {took:?}");
        assert!(took < INTERVAL * 3 / 2, "catch-up must not pace by INTERVAL: {took:?}");
        client.join().unwrap();
    });
    assert_eq!(probe.timestamps(), (1..=300).collect::<Vec<_>>());
}

#[test]
fn a_store_reset_clears_first_and_redelivers() {
    let (f, probe) = (Fixture::new(), Arc::new(Probe::default()));
    f.run(|f, _| {
        let client = probe.start(&f.label);
        f.events.push(event(1));
        wait_until("first event", || probe.timestamps() == [1]);
        f.events.clear(); // new epoch, like a restarted observer
        f.events.push(event(2));
        wait_until("re-delivery", || probe.timestamps() == [1, 2]);
        client.join().unwrap();
    });
    assert_eq!(*probe.log.lock().unwrap(), ["event", "clear", "event"]);
    assert_eq!(probe.last_report().unwrap().counters.epoch_resets, 1);
}

#[test]
fn without_an_observer_the_report_is_unavailable_and_failures_grow() {
    let probe = Arc::new(Probe::default());
    let client = probe.start(&label());
    wait_until("two failures", || probe.last_report().is_some_and(|r| r.consecutive_failures >= 2));
    let report = probe.last_report().unwrap();
    assert_eq!(report.status, Status::ObserverUnavailable);
    assert!(report.last_ok_at_ms.is_none());
    client.join().unwrap();
    assert!(probe.events.lock().unwrap().is_empty());
}

#[test]
fn stop_and_join_return_within_the_bound_while_backing_off() {
    let probe = Arc::new(Probe::default());
    let client = probe.start(&label());
    wait_until("a failure", || probe.last_report().is_some());
    let started = Instant::now();
    client.stop();
    assert!(started.elapsed() < Duration::from_millis(50), "stop must not block");
    client.join().unwrap();
    let took = started.elapsed();
    println!("stop+join while backing off: {took:?}");
    assert!(took < STOP_BOUND, "{took:?}");
}

#[test]
fn stop_and_join_return_within_the_bound_while_a_poll_is_in_flight() {
    let (f, probe) = (Fixture::new(), Arc::new(Probe::default()));
    f.run(|f, _| {
        let holder = Session::connect(PipeStream::connect(&f.label, Duration::from_secs(2)).unwrap(), |s| s.verify_peer_user()).unwrap();
        let client = probe.start(&f.label); // its connect waits on the busy pipe
        sleep(Duration::from_millis(100));
        assert!(probe.last_report().is_none(), "the poll should still be in flight");
        let started = Instant::now();
        client.join().unwrap();
        let took = started.elapsed();
        println!("stop+join with a poll in flight: {took:?}");
        assert!(took < STOP_BOUND, "{took:?}");
        drop(holder);
    });
}

#[test]
fn dropping_without_join_returns_at_once_and_the_thread_still_ends() {
    let probe = Arc::new(Probe::default());
    let client = probe.start(&label());
    wait_until("a failure", || probe.last_report().is_some());
    let started = Instant::now();
    drop(client);
    assert!(started.elapsed() < Duration::from_millis(50));
    // The thread owns the callback clones; they are released only when it exits.
    let took = wait_until("the thread to exit", || Arc::strong_count(&probe) == 1);
    assert!(took < STOP_BOUND, "{took:?}");
}

fn panicking(f: &Fixture, deliver: bool, clear: bool, report: bool) -> (Client, Arc<Mutex<Vec<Report>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let r = seen.clone();
    let client = Client::start(f.label.clone(),
        Arc::new(move |_| if deliver { panic!("synthetic deliver panic") }),
        Arc::new(move || if clear { panic!("synthetic clear panic") }),
        Arc::new(move |rep| { if report { panic!("synthetic report panic") } r.lock().unwrap().push(*rep); }));
    (client, seen)
}

fn finished(client: &Client) -> Duration { wait_until("the thread to end", || client.is_finished()) }

#[test]
fn a_panic_in_deliver_ends_the_loop_surfaces_through_join_and_publishes_a_final_report() {
    let f = Fixture::new();
    f.run(|f, _| {
        f.events.push(event(1));
        let (client, reports) = panicking(f, true, false, false);
        let took = finished(&client);
        assert!(took < STOP_BOUND, "{took:?}");
        assert!(client.join().is_err(), "the panic must reach the host");
        let last = *reports.lock().unwrap().last().expect("a final report");
        assert_eq!(last.ended, Some(End::Panicked));
        assert_eq!(reports.lock().unwrap().len(), 1, "no polling resumes after a panic");
    });
}

#[test]
fn a_panic_in_clear_is_surfaced_the_same_way() {
    let f = Fixture::new();
    f.run(|f, _| {
        f.events.push(event(1));
        let (client, reports) = panicking(f, false, true, false);
        sleep(Duration::from_millis(200));
        f.events.clear(); // epoch change: the next page is a reset
        f.events.push(event(2));
        finished(&client);
        assert!(client.join().is_err());
        assert_eq!(reports.lock().unwrap().last().unwrap().ended, Some(End::Panicked));
    });
}

#[test]
fn a_panic_in_report_is_surfaced_even_though_no_final_report_can_be_published() {
    let f = Fixture::new();
    f.run(|f, _| {
        let (client, reports) = panicking(f, false, false, true);
        finished(&client);
        assert!(client.join().is_err());
        assert!(reports.lock().unwrap().is_empty());
    });
}

#[test]
fn a_normal_stop_publishes_a_final_stopped_report() {
    let probe = Arc::new(Probe::default());
    let client = probe.start(&label());
    wait_until("a failure", || probe.last_report().is_some());
    assert!(!client.is_finished());
    client.join().unwrap();
    let last = probe.last_report().unwrap();
    assert_eq!(last.ended, Some(End::Stopped));
    assert_eq!(last.status, Status::ObserverUnavailable);
    assert!(probe.reports.lock().unwrap().iter().filter(|r| r.ended.is_some()).count() == 1);
}

#[test]
fn stop_is_noticed_between_events_of_one_page() {
    let (f, delivered) = (Fixture::new(), Arc::new(AtomicUsize::new(0)));
    f.run(|f, _| {
        for ts in 1..=128 { f.events.push(event(ts)); }
        let d = delivered.clone();
        let client = Client::start(f.label.clone(),
            Arc::new(move |_| { d.fetch_add(1, Ordering::SeqCst); sleep(Duration::from_millis(100)); }),
            Arc::new(|| {}), Arc::new(|_| {}));
        wait_until("first event", || delivered.load(Ordering::SeqCst) >= 1);
        let started = Instant::now();
        client.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(delivered.load(Ordering::SeqCst) < 10);
    });
}

mod probes;
