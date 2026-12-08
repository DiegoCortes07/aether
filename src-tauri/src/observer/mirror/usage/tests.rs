use super::*;
use crate::model::Agent;
use crate::observer::api::{HostFacts, HostStatus};
use crate::usage::{ClaudeUsageStatus, ClaudeStatusSink};
use crate::observer::mirror::transport::{query, Query};
use crate::observer::server::serve;
use crate::observer::status_view::ObserverFacts;
use crate::store::EventStore;
use crate::usage::UsageWindow;
use std::io;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::thread::{scope, sleep, ScopedJoinHandle};
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(10);
/// A round every 40 ms so "the next round" is observable in a test.
const FAST: Duration = Duration::from_millis(40);
/// Time for several rounds to pass when the test asserts that nothing happens.
const SETTLE: Duration = Duration::from_millis(400);
const STOP_BOUND: Duration = Duration::from_millis(3 * 500 + 50 + 500);

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("mirror-usage-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn plan(agent: Agent, percent: f64, updated_ms: u64) -> PlanUsage {
    PlanUsage {
        agent, plan: None, updated_ms, source: "test".into(),
        windows: vec![UsageWindow { label: "5 hours".into(), used_percent: percent, window_mins: Some(300), resets_at: None }],
    }
}

/// Real `serve` over in-memory stores on a unique local pipe.
struct Fixture { events: EventStore, usage: UsageStore, claude: Mutex<Option<ClaudeUsageStatus>>, write_failures: Mutex<Option<u64>>, feed: Mutex<Option<crate::agent_feed::worker::CoverageSnapshot>>, stop: AtomicBool, label: String }
impl Fixture {
    fn new() -> Self {
        Self { events: EventStore::new(16), usage: UsageStore::new(), claude: Mutex::new(None), write_failures: Mutex::new(None), feed: Mutex::new(None), stop: AtomicBool::new(false), label: label() }
    }
    fn run<R>(&self, body: impl FnOnce(&Self, &ScopedJoinHandle<'_, io::Result<()>>) -> R) -> R {
        struct StopOnDrop<'a>(&'a AtomicBool); // a panicking body must not leave the server running
        impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
        scope(|s| {
            let server = s.spawn(|| serve(&self.label, Duration::from_secs(3), &self.events, &self.usage,
                || HostFacts { status: HostStatus { capture_enabled: true }, claude: self.claude.lock().unwrap().clone(), write_failures: *self.write_failures.lock().unwrap(), feed: self.feed.lock().unwrap().clone(), away: None, agy: None }, &self.stop));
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

/// The host side: a local store and a sink that records what was fed and, like the real usage
/// sink, writes it into that store.
struct Host { local: Arc<UsageStore>, fed: Arc<Mutex<Vec<PlanUsage>>>, statuses: Arc<Mutex<Vec<ClaudeUsageStatus>>>, facts: Arc<Mutex<Vec<ObserverFacts>>> }
impl Host {
    fn new() -> Self { Self { local: Arc::new(UsageStore::new()), fed: Arc::default(), statuses: Arc::default(), facts: Arc::default() } }
    fn sink(&self) -> UsageSink {
        let (local, fed) = (self.local.clone(), self.fed.clone());
        Arc::new(move |usage| { fed.lock().unwrap().push(usage.clone()); local.set(usage); })
    }
    fn start(&self, label: &str) -> UsageMirror { UsageMirror::start_every(label.to_owned(), self.sink(), self.local.clone(), self.status_sink(), self.facts_sink(), FAST) }
    fn facts_sink(&self) -> FactsSink { let seen = self.facts.clone(); Arc::new(move |facts| seen.lock().unwrap().push(facts)) }
    fn facts(&self) -> Vec<ObserverFacts> { self.facts.lock().unwrap().clone() }
    fn status_sink(&self) -> ClaudeStatusSink { let seen = self.statuses.clone(); Arc::new(move |status| seen.lock().unwrap().push(status)) }
    fn statuses(&self) -> Vec<ClaudeUsageStatus> { self.statuses.lock().unwrap().clone() }
    fn fed(&self) -> Vec<(Agent, u64)> { self.fed.lock().unwrap().iter().map(|u| (u.agent, u.updated_ms)).collect() }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_observers_usage_reaches_the_sink_once_with_the_value_intact() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 42.0, 100));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the first feed", || !h.fed().is_empty());
        sleep(SETTLE); // many further rounds with the same entry
        mirror.join().unwrap();
    });
    assert_eq!(h.fed(), [(Agent::Claude, 100)]);
    assert_eq!(h.fed.lock().unwrap()[0], plan(Agent::Claude, 42.0, 100));
}

#[test]
fn only_a_strictly_newer_entry_is_fed_again() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 10.0, 100));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the first feed", || h.fed().len() == 1);
        f.usage.set(plan(Agent::Claude, 10.0, 100)); // same updated_ms: nothing new
        sleep(SETTLE);
        assert_eq!(h.fed().len(), 1);
        f.usage.set(plan(Agent::Claude, 20.0, 101));
        wait_until("the newer entry", || h.fed().len() == 2);
        f.usage.set(plan(Agent::Claude, 5.0, 50)); // older than what we hold: ignored
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert_eq!(h.fed(), [(Agent::Claude, 100), (Agent::Claude, 101)]);
}

#[test]
fn a_local_entry_newer_than_the_observers_is_not_overwritten_and_other_agents_still_feed() {
    let (f, h) = (Fixture::new(), Host::new());
    h.local.set(plan(Agent::Claude, 77.0, 500)); // e.g. fresh from the host's own OAuth poller
    f.usage.set(plan(Agent::Claude, 10.0, 100));
    f.usage.set(plan(Agent::Codex, 30.0, 100));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the codex feed", || h.fed().contains(&(Agent::Codex, 100)));
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert_eq!(h.fed(), [(Agent::Codex, 100)]);
    let claude = h.local.all().into_iter().find(|u| u.agent == Agent::Claude).unwrap();
    assert_eq!((claude.updated_ms, claude.windows[0].used_percent), (500, 77.0));
}

#[test]
fn an_equal_local_entry_is_not_fed() {
    let (f, h) = (Fixture::new(), Host::new());
    h.local.set(plan(Agent::Claude, 77.0, 100));
    f.usage.set(plan(Agent::Claude, 10.0, 100));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert!(h.fed().is_empty());
}

#[test]
fn without_an_observer_nothing_is_fed_and_the_thread_keeps_running() {
    let h = Host::new();
    let mirror = h.start(&label());
    sleep(SETTLE);
    assert!(!mirror.is_finished());
    assert!(h.fed().is_empty());
    mirror.join().unwrap();
}

#[test]
fn the_mirror_recovers_when_the_observer_appears_later() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 1.0, 9));
    let mirror = h.start(&f.label);
    sleep(SETTLE);
    assert!(h.fed().is_empty());
    f.run(|_, _| wait_until("the feed after the observer started", || h.fed() == [(Agent::Claude, 9)]));
    mirror.join().unwrap();
}

#[test]
fn stop_is_nonblocking_and_join_is_bounded_even_with_a_slow_interval() {
    let h = Host::new();
    let mirror = UsageMirror::start_every(label(), h.sink(), h.local.clone(), Arc::new(|_| {}), Arc::new(|_| {}), Duration::from_secs(60));
    sleep(Duration::from_millis(100));
    let started = Instant::now();
    mirror.stop();
    assert!(started.elapsed() < Duration::from_millis(50), "stop must not block");
    mirror.join().unwrap();
    assert!(started.elapsed() < STOP_BOUND, "{:?}", started.elapsed());
}

#[test]
fn the_first_query_does_not_wait_for_the_interval() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 1.0, 1));
    f.run(|f, _| {
        let mirror = UsageMirror::start_every(f.label.clone(), h.sink(), h.local.clone(), Arc::new(|_| {}), Arc::new(|_| {}), Duration::from_secs(60));
        wait_until("the immediate first query", || h.fed().len() == 1);
        mirror.join().unwrap();
    });
}

#[test]
fn dropping_without_join_ends_the_thread() {
    let h = Host::new();
    let mirror = h.start(&label());
    let stop = mirror.stop.clone();
    drop(mirror);
    assert!(stop.load(Ordering::SeqCst));
    // The detached thread holds the other clone until it ends.
    wait_until("the detached thread to end", || Arc::strong_count(&stop) == 1);
}

#[test]
fn a_panicking_sink_ends_the_loop_and_join_reports_it() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 1.0, 1));
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let sink: UsageSink = Arc::new(move |_| { counted.fetch_add(1, Ordering::SeqCst); panic!("synthetic sink panic") });
    f.run(|f, _| {
        let mirror = UsageMirror::start_every(f.label.clone(), sink, h.local.clone(), Arc::new(|_| {}), Arc::new(|_| {}), FAST);
        wait_until("the thread to end", || mirror.is_finished());
        sleep(SETTLE);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "no polling resumes after a panic");
        assert!(mirror.join().is_err(), "the panic must reach the host");
    });
}

// The two tests below were designed by the independent verifier of U14a-4c2.

#[test]
fn stop_requested_inside_the_sink_prevents_the_remaining_entries_of_the_response() {
    let f = Fixture::new();
    for (i, agent) in [Agent::Claude, Agent::Codex, Agent::Agy].into_iter().enumerate() {
        f.usage.set(plan(agent, 1.0, 10 + i as u64));
    }
    let local = Arc::new(UsageStore::new());
    let flag: Arc<std::sync::OnceLock<Arc<AtomicBool>>> = Arc::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let (cell, counted) = (flag.clone(), calls.clone());
    let sink: UsageSink = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        let stop = loop { if let Some(s) = cell.get() { break s.clone(); } sleep(Duration::from_millis(1)); };
        stop.store(true, Ordering::SeqCst);
    });
    f.run(|f, _| {
        let mirror = UsageMirror::start_every(f.label.clone(), sink, local.clone(), Arc::new(|_| {}), Arc::new(|_| {}), Duration::from_secs(60));
        flag.set(mirror.stop.clone()).unwrap();
        wait_until("the first entry", || calls.load(Ordering::SeqCst) >= 1);
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1, "no further entry may be fed once stop was requested");
}

#[test]
fn stop_and_join_stay_bounded_while_an_idle_peer_holds_the_serial_server() {
    use crate::observer::mirror::Client;
    use crate::observer::ipc::IpcStream;
    let (f, h) = (Fixture::new(), Host::new());
    f.run(|f, _| {
        let holder = IpcStream::connect(&f.label, Duration::from_secs(1)).unwrap(); // idle: no handshake
        let client = Client::start(f.label.clone(), Arc::new(|_| {}), Arc::new(|| {}), Arc::new(|_| {}));
        let merge = UsageMirror::start(f.label.clone(), h.sink(), h.local.clone(), h.status_sink(), h.facts_sink());
        sleep(Duration::from_millis(100));
        let started = Instant::now();
        client.stop();
        merge.stop();
        client.join().unwrap();
        merge.join().unwrap();
        let took = started.elapsed();
        drop(holder);
        assert!(took < Duration::from_millis(1500), "stop+join took {took:?}");
    });
}

fn status(at: u64) -> ClaudeUsageStatus { ClaudeUsageStatus::received(true, at) }

#[test]
fn the_observers_claude_status_is_delivered_once_and_again_only_when_it_changes() {
    let (f, h) = (Fixture::new(), Host::new());
    *f.claude.lock().unwrap() = Some(status(1));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the first status", || h.statuses().len() == 1);
        sleep(SETTLE); // many rounds with the same value
        assert_eq!(h.statuses(), [status(1)]);
        *f.claude.lock().unwrap() = Some(status(2));
        wait_until("the changed status", || h.statuses().len() == 2);
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert_eq!(h.statuses(), [status(1), status(2)]);
    assert!(h.fed().is_empty(), "a status alone feeds no usage entry");
}

#[test]
fn no_status_means_no_callback_and_usage_still_flows() {
    let (f, h) = (Fixture::new(), Host::new());
    f.usage.set(plan(Agent::Claude, 10.0, 100));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the usage feed", || h.fed().len() == 1);
        sleep(SETTLE);
        mirror.join().unwrap();
    });
    assert!(h.statuses().is_empty());
}

// Designed by the independent verifier.
#[test]
fn a_status_a_b_a_sequence_is_three_deliveries_and_a_gap_without_status_keeps_the_last() {
    let (f, h) = (Fixture::new(), Host::new());
    *f.claude.lock().unwrap() = Some(status(1));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("A", || h.statuses().len() == 1);
        *f.claude.lock().unwrap() = None; sleep(SETTLE);
        *f.claude.lock().unwrap() = Some(status(1)); sleep(SETTLE);
        assert_eq!(h.statuses(), [status(1)]);
        *f.claude.lock().unwrap() = Some(status(2)); wait_until("B", || h.statuses().len() == 2);
        *f.claude.lock().unwrap() = Some(status(1)); wait_until("A again", || h.statuses().len() == 3);
        mirror.join().unwrap();
    });
}

// Designed by the independent verifier.
#[test]
fn a_panicking_status_sink_ends_the_thread_and_join_reports_it() {
    let (f, h) = (Fixture::new(), Host::new());
    *f.claude.lock().unwrap() = Some(status(1));
    f.run(|f, _| {
        let mirror = UsageMirror::start_every(f.label.clone(), h.sink(), h.local.clone(), Arc::new(|_| panic!("synthetic")), Arc::new(|_| {}), FAST);
        wait_until("the thread to end", || mirror.is_finished());
        assert!(mirror.join().is_err());
    });
}

#[test]
fn the_observers_write_failures_are_fetched_every_round_and_follow_the_observer() {
    let (f, h) = (Fixture::new(), Host::new());
    *f.write_failures.lock().unwrap() = Some(2);
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the first facts", || !h.facts().is_empty());
        assert_eq!(h.facts()[0], ObserverFacts { capture_enabled: true, write_failures: Some(2), build: Some(crate::observer::build_id::BUILD_ID.to_owned()) });
        *f.write_failures.lock().unwrap() = Some(5);
        wait_until("the changed count", || h.facts().last().is_some_and(|facts| facts.write_failures == Some(5)));
        *f.write_failures.lock().unwrap() = None; // an observer that predates the field
        wait_until("an absent count", || h.facts().last().is_some_and(|facts| facts.write_failures.is_none()));
        mirror.join().unwrap();
    });
}

#[test]
fn without_a_server_no_facts_arrive_and_nothing_panics() {
    let h = Host::new();
    let mirror = UsageMirror::start_every(label(), h.sink(), h.local.clone(), h.status_sink(), h.facts_sink(), FAST);
    sleep(SETTLE);
    assert!(h.facts().is_empty());
    assert!(h.fed().is_empty());
    assert!(!mirror.is_finished());
    assert!(mirror.join().is_ok());
}

#[test]
fn a_panicking_facts_sink_ends_the_loop_and_join_reports_it() {
    let (f, h) = (Fixture::new(), Host::new());
    f.run(|f, _| {
        let mirror = UsageMirror::start_every(f.label.clone(), h.sink(), h.local.clone(), h.status_sink(), Arc::new(|_| panic!("synthetic")), FAST);
        wait_until("the thread to end", || mirror.is_finished());
        assert!(mirror.join().is_err());
    });
}

fn stream(source: crate::agent_feed::schedule::Source, session: &str) -> crate::agent_feed::schedule::StreamKey {
    crate::agent_feed::schedule::StreamKey { source, session_id: session.to_owned(), actor_id: None }
}

type Seen = Arc<Mutex<Vec<Vec<(crate::agent_feed::schedule::StreamKey, crate::agent_feed::Coverage)>>>>;

fn feed_host() -> (Seen, super::FeedSink) {
    let seen: Seen = Arc::default();
    let slot = seen.clone();
    (seen, Arc::new(move |coverage| slot.lock().unwrap().push(coverage)))
}

#[test]
fn the_observers_feed_coverage_reaches_the_feed_sink_and_follows_the_observer() {
    use crate::agent_feed::{schedule::Source, Coverage};
    let (f, h) = (Fixture::new(), Host::new());
    let snapshot: crate::agent_feed::worker::CoverageSnapshot = Arc::new(Mutex::new(vec![(stream(Source::Claude, "s1"), Coverage::Complete)]));
    *f.feed.lock().unwrap() = Some(snapshot.clone());
    let (seen, on_feed) = feed_host();
    f.run(|f, _| {
        let mirror = UsageMirror::spawn(f.label.clone(), h.sink(), h.local.clone(), h.status_sink(), Arc::new(|_| {}), h.facts_sink(), Some(on_feed), FAST);
        wait_until("the first coverage", || !seen.lock().unwrap().is_empty());
        assert_eq!(seen.lock().unwrap()[0], vec![(stream(Source::Claude, "s1"), Coverage::Complete)]);
        // The feed worker publishes a later pass: the next round delivers it whole.
        *snapshot.lock().unwrap() = vec![(stream(Source::Codex, "s2"), Coverage::Stalled)];
        wait_until("the changed coverage", || seen.lock().unwrap().last().is_some_and(|c| c == &vec![(stream(Source::Codex, "s2"), Coverage::Stalled)]));
        mirror.join().unwrap();
    });
}

#[test]
fn an_observer_that_sends_no_feed_never_calls_the_feed_sink() {
    let (f, h) = (Fixture::new(), Host::new());
    let (seen, on_feed) = feed_host();
    f.run(|f, _| {
        let mirror = UsageMirror::spawn(f.label.clone(), h.sink(), h.local.clone(), h.status_sink(), Arc::new(|_| {}), h.facts_sink(), Some(on_feed), FAST);
        wait_until("two facts rounds, so Status was answered", || h.facts().len() >= 2);
        assert!(seen.lock().unwrap().is_empty(), "no field means no call: the client keeps what it had");
        mirror.join().unwrap();
    });
}

#[test]
fn a_mirror_started_without_a_feed_sink_still_merges_facts_as_before() {
    use crate::agent_feed::{schedule::Source, Coverage};
    let (f, h) = (Fixture::new(), Host::new());
    *f.feed.lock().unwrap() = Some(Arc::new(Mutex::new(vec![(stream(Source::Pi, "p"), Coverage::Partial)])));
    f.run(|f, _| {
        let mirror = h.start(&f.label);
        wait_until("the facts", || !h.facts().is_empty());
        assert!(h.facts()[0].capture_enabled);
        mirror.join().unwrap();
    });
}
