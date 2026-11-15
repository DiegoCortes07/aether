use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

fn ok(total: f64) -> Report {
    Report::Ok { available: true, currency: "USD".into(), total, granted: 0.0, topped_up: total, updated_ms: 1 }
}

/// Waits (bounded) until `done` holds.
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_first_reading_comes_at_once_on_another_thread_and_is_none_until_then() {
    let (release, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    let caller = std::thread::current().id();
    let started = Instant::now();
    let balance = Balance::start(Duration::from_secs(3600), move |_| {
        assert_ne!(std::thread::current().id(), caller, "never on the caller's thread");
        let _ = gate.lock().unwrap().recv();
        ok(12.5)
    });
    assert!(started.elapsed() < Duration::from_secs(1), "starting does not wait for the reading");
    assert_eq!(balance.report(), None, "nothing is shown before the first answer");
    release.send(()).unwrap();
    until("the first reading", || balance.report().is_some());
    assert_eq!(balance.report(), Some(ok(12.5)));
}

#[test]
fn it_reads_again_every_interval_and_keeps_the_newest_answer() {
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let balance = Balance::start(Duration::from_millis(5), move |_| ok(count.fetch_add(1, Ordering::SeqCst) as f64));
    until("three readings", || reads.load(Ordering::SeqCst) >= 3);
    until("the slot follows", || matches!(balance.report(), Some(Report::Ok { total, .. }) if total >= 2.0));
}

#[test]
fn dropping_it_ends_the_reader() {
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let balance = Balance::start(Duration::from_millis(5), move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Report::NoKey
    });
    until("a reading", || reads.load(Ordering::SeqCst) >= 1);
    drop(balance);
    // One reading may be in flight when the drop lands; after it, the count holds still.
    std::thread::sleep(Duration::from_millis(40));
    let after = reads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(reads.load(Ordering::SeqCst), after, "no reading after the reader ended");
}

#[test]
fn a_long_interval_does_not_keep_the_reader_alive_after_the_drop() {
    let ended = Arc::new(AtomicUsize::new(0));
    struct Flag(Arc<AtomicUsize>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let flag = Flag(ended.clone());
    let balance = Balance::start(Duration::from_secs(3600), move |_| {
        let _held = &flag;
        Report::NoKey
    });
    until("the first reading", || balance.report().is_some());
    drop(balance);
    until("the thread ended and dropped what it held", || ended.load(Ordering::SeqCst) == 1);
}

#[test]
fn the_reading_gets_the_current_time_for_the_services_cache() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let times = seen.clone();
    let before = crate::collector::now_ms();
    let balance = Balance::start(Duration::from_secs(3600), move |now| {
        times.lock().unwrap().push(now);
        Report::NoKey
    });
    until("a reading", || balance.report().is_some());
    let now = seen.lock().unwrap()[0];
    assert!(now >= before && now <= crate::collector::now_ms(), "{now}");
}

#[test]
fn a_refresh_reads_again_at_once_with_the_cache_bypassed_and_dropping_still_ends_the_reader() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let balance = Balance::start_forced(Duration::from_secs(3600), move |_, force| {
        log.lock().unwrap().push(force);
        Report::NoKey
    });
    until("the first reading", || seen.lock().unwrap().len() == 1);
    assert_eq!(*seen.lock().unwrap(), vec![false], "the poll never forces");
    balance.refresh();
    until("the extra reading", || seen.lock().unwrap().len() == 2);
    assert_eq!(*seen.lock().unwrap(), vec![false, true], "the refresh forces, long before the interval");
    drop(balance);
    std::thread::sleep(Duration::from_millis(60));
    balance_still(&seen, 2);
}

fn balance_still(seen: &Arc<Mutex<Vec<bool>>>, n: usize) {
    assert_eq!(seen.lock().unwrap().len(), n, "no reading after the drop");
}
