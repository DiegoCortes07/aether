//! Probes P1, P5, P6 and P8 were designed by the independent verifier of U14a-4a.
use super::*;
use crate::observer::api::{Request, Response};
use crate::observer::protocol::Session as ProbeSession;
use crate::observer::windows_pipe::LocalPipeEndpoint;
use crate::store::{CursorGap, EventCursor, EventPage};

fn contend(label: &str, dur: Duration) -> (u32, u32, Duration) {
    let (mut ok, mut bad, mut worst) = (0, 0, Duration::ZERO);
    let begun = Instant::now();
    while begun.elapsed() < dur {
        let t = Instant::now();
        match query(label, Query::Status, Duration::from_secs(2)) { Ok(_) => ok += 1, Err(_) => bad += 1 }
        worst = worst.max(t.elapsed());
        sleep(Duration::from_millis(20));
    }
    (ok, bad, worst)
}

fn flood(name: &str, produce: impl Fn(&EventStore, &AtomicBool) + Sync) {
    let (f, probe) = (Fixture::new(), Arc::new(Probe::default()));
    f.run(|f, _| {
        let done = AtomicBool::new(false);
        scope(|s| {
            s.spawn(|| produce(&f.events, &done));
            let client = probe.start(&f.label);
            let other = s.spawn(|| contend(&f.label, Duration::from_secs(3)));
            sleep(Duration::from_secs(3));
            let polls = probe.reports.lock().unwrap().len();
            let t = Instant::now();
            client.join().unwrap();
            let took = t.elapsed();
            done.store(true, Ordering::Relaxed);
            let (ok, bad, worst) = other.join().unwrap();
            println!("{name}: polls={polls} join={took:?} other ok={ok} failed={bad} worst={worst:?}");
            assert!(took < STOP_BOUND, "{took:?}");
            assert_eq!(bad, 0, "another client must still be served");
        });
    });
}

#[test]
fn probe_p1_continuous_full_pages() {
    flood("P1", |events, done| { let mut ts = 0; while !done.load(Ordering::Relaxed) { ts += 1; events.push(event(ts)); } });
}

#[test]
fn probe_p5_ordering_across_resets_under_concurrent_clears() {
    let f = Fixture::new();
    let trace: Arc<Mutex<Vec<Option<u64>>>> = Arc::new(Mutex::new(vec![]));
    f.run(|f, _| {
        let (d, c) = (trace.clone(), trace.clone());
        let client = Client::start(f.label.clone(),
            Arc::new(move |e| d.lock().unwrap().push(Some(e.ts))),
            Arc::new(move || c.lock().unwrap().push(None)), Arc::new(|_| {}));
        for i in 1..=60_000u64 {
            if i % 4000 == 0 { f.events.clear(); }
            f.events.push(event(i));
            if i % 300 == 0 { sleep(Duration::from_millis(1)); }
        }
        wait_until("final event", || trace.lock().unwrap().iter().rev().find_map(|x| *x) == Some(60_000));
        client.join().unwrap();
    });
    let trace = trace.lock().unwrap();
    let mut segments: Vec<Vec<u64>> = vec![vec![]];
    for x in trace.iter() { match x { None => segments.push(vec![]), Some(ts) => segments.last_mut().unwrap().push(*ts) } }
    for w in segments.windows(2) {
        if let (Some(a), Some(b)) = (w[0].last(), w[1].first()) { assert!(b > a, "segment overlap {a} then {b}"); }
    }
    for seg in &segments { assert!(seg.windows(2).all(|p| p[0] < p[1])); }
    let all: Vec<u64> = segments.iter().flatten().copied().collect();
    let mut sorted = all.clone(); sorted.sort(); sorted.dedup();
    assert_eq!(sorted.len(), all.len(), "duplicate events across a reset");
}

#[test]
fn probe_p6_report_matches_what_was_delivered() {
    let f = Fixture::new();
    let delivered = Arc::new(AtomicUsize::new(0));
    let bad = Arc::new(Mutex::new(Vec::<String>::new()));
    let reports = Arc::new(Mutex::new(Vec::<Report>::new()));
    f.run(|f, _| {
        for ts in 1..=300 { f.events.push(event(ts)); }
        let (d, d2, m, r) = (delivered.clone(), delivered.clone(), bad.clone(), reports.clone());
        let client = Client::start(f.label.clone(),
            Arc::new(move |_| { d.fetch_add(1, Ordering::SeqCst); }), Arc::new(|| {}),
            Arc::new(move |rep| {
                let got = d2.load(Ordering::SeqCst) as u64;
                if rep.counters.events_applied != got { m.lock().unwrap().push(format!("applied {} vs delivered {got}", rep.counters.events_applied)); }
                r.lock().unwrap().push(*rep);
            }));
        wait_until("300", || delivered.load(Ordering::SeqCst) == 300);
        client.join().unwrap();
    });
    assert!(bad.lock().unwrap().is_empty(), "{:?}", bad.lock().unwrap());
    let reports = reports.lock().unwrap();
    assert!(reports.len() >= 3 && reports.windows(2).all(|w| w[1].counters.events_applied - w[0].counters.events_applied <= 128));
}

#[test]
fn probe_p8_hostile_observer_answering_reset_forever() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let stop = AtomicBool::new(false);
    scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                let Ok(stream) = endpoint.accept(Duration::from_millis(200)) else { let _ = endpoint.reset(); continue };
                if let Ok(mut session) = ProbeSession::accept(stream, |p: &PipeStream| p.verify_peer_user()) {
                    if session.read::<Request>().is_ok() {
                        let c = EventCursor { epoch: "hostile".into(), sequence: 0 };
                        let page = EventPage { events: vec![], next: c.clone(), highwater: c, gap: Some(CursorGap::EpochMismatch) };
                        let _ = session.write(&Response::Events { page, omitted: 0 });
                    }
                }
                let _ = endpoint.reset();
            }
        });
        let probe = Arc::new(Probe::default());
        let client = probe.start(&name);
        let other = s.spawn(|| contend(&name, Duration::from_secs(3)));
        sleep(Duration::from_secs(3));
        let polls = probe.reports.lock().unwrap().len();
        let t = Instant::now();
        client.join().unwrap();
        assert!(t.elapsed() < STOP_BOUND);
        let (_, bad, _) = other.join().unwrap();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(bad, 0);
        println!("hostile reset: {polls} polls in 3 s");
        assert!(polls < 300, "a reset loop must back off: {polls} polls");
    });
}
