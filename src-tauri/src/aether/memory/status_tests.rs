use super::*;
use serde_json::json;
use std::sync::{atomic::{AtomicUsize, Ordering}, mpsc};
use std::time::Duration;

struct Probe {
    calls: AtomicUsize,
    entered: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    result: Result<(), MemFailure>,
}
impl MemoryClient for Probe {
    fn health(&self) -> Result<(), MemFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv_timeout(Duration::from_secs(2)).unwrap();
        self.result
    }
    fn search(&self, _: &str, _: &str, _: usize) -> Result<Page, MemFailure> { panic!("health must not read memory") }
    fn context(&self, _: &str) -> Result<MemContext, MemFailure> { panic!("health must not read memory") }
}
fn await_status(aether: &Aether, expected: &str) {
    let _ = aether.memory_status();
    aether.finish_memory_probe();
    assert_eq!(aether.memory_status(), expected);
}

#[test]
fn blocked_probe_does_not_block_install_or_status_and_is_single_flight() {
    let r = rig(&[], none());
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let fake = Arc::new(Probe { calls: AtomicUsize::new(0), entered, release: Mutex::new(wait), result: Ok(()) });
    let (done, completion) = mpsc::channel();
    let aether = r.aether.clone();
    let client = fake.clone();
    let worker = std::thread::spawn(move || {
        aether.set_memory_client(client);
        for _ in 0..100 { assert_eq!(aether.memory_status(), "unknown"); }
        done.send(()).unwrap();
    });
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    completion.recv_timeout(Duration::from_secs(1)).expect("startup/render waited for health");
    release.send(()).unwrap();
    worker.join().unwrap();
    await_status(&r.aether, "available");
    for _ in 0..100 { assert_eq!(r.aether.memory_status(), "available"); }
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1, "cached calls must respect refresh cadence");
    assert!(r.aether.memory_status_label().ends_with("disponible"));
}

#[test]
fn probe_errors_and_unsupported_clients_stay_unavailable() {
    let r = rig(&[], none());
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    r.aether.set_memory_client(Arc::new(Probe { calls: AtomicUsize::new(0), entered, release: Mutex::new(wait), result: Err(MemFailure::Server) }));
    assert_eq!(r.aether.memory_status(), "unknown");
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    release.send(()).unwrap();
    await_status(&r.aether, "unavailable");
    assert!(r.aether.memory_status_label().ends_with("no disponible"));
    // Unsupported trait health is fail-closed and never invokes search/context.
    let fake = FakeMemory::new(Ok(page(vec![])), Ok(ctx("secret")));
    r.aether.set_memory_client(fake.clone());
    await_status(&r.aether, "unavailable");
    assert!(fake.calls().is_empty());
}

#[test]
fn offline_health_never_opens_a_socket() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let client = crate::engram::Engram::with_base(&format!("http://{}", listener.local_addr().unwrap()), true).unwrap();
    let r = rig(&[], none());
    r.aether.set_memory_client(Arc::new(client));
    await_status(&r.aether, "offline");
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    assert!(r.aether.memory_status_label().ends_with("sin conexión"));
}

#[test]
fn memory_status_is_read_only_and_has_no_memory_payload() {
    let r = rig(&[], none());
    let status = mem(&r, "memory_status", json!({}));
    assert_eq!(status, json!({"origin":"engram:health", "kind":"diagnostic",
        "endpoint":"127.0.0.1:7437", "state":"unavailable"}));
    let rejected = mem(&r, "memory_status", json!({"project":"other"}));
    assert_eq!(rejected["state"], "refused");
    assert_eq!(mem(&r, "memory_status", json!({})), status);
}

#[test]
fn stale_client_completion_cannot_overwrite_replacement_status() {
    let r = rig(&[], none());
    let (entered, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    r.aether.set_memory_client(Arc::new(Probe { calls: AtomicUsize::new(0), entered, release: Mutex::new(wait), result: Ok(()) }));
    assert_eq!(r.aether.memory_status(), "unknown");
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    let stale_worker = r.aether.take_memory_probe().unwrap();
    let replacement = FakeMemory::new(Ok(page(vec![])), Ok(ctx("never read")));
    r.aether.set_memory_client(replacement.clone());
    await_status(&r.aether, "unavailable");
    release.send(()).unwrap();
    stale_worker.join().unwrap();
    assert_eq!(r.aether.memory_status(), "unavailable");
    assert!(replacement.calls().is_empty());
}

#[test]
fn installing_a_client_does_not_probe_until_explicit_status_read() {
    let r = rig(&[], none());
    let (entered, _ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let fake = Arc::new(Probe { calls: AtomicUsize::new(0), entered, release: Mutex::new(wait), result: Ok(()) });
    r.aether.set_memory_client(fake.clone());
    // Joining is a deterministic barrier if the setter incorrectly launched a worker.
    release.send(()).unwrap();
    r.aether.finish_memory_probe();
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    assert_eq!(r.aether.memory_status(), "unknown");
    r.aether.finish_memory_probe();
    assert_eq!(r.aether.memory_status(), "available");
}

#[test]
fn memory_rules_require_explicit_provenance_and_ordered_retrieval() {
    for text in ["\"tool\":\"memory_status\"", "memory_context → memory_search → memory_observation",
        "Observado", "Recordado", "Inferido", "World", "agent_status", "project_card",
        "fuente e incertidumbre", "no elijas un ganador por antigüedad"] {
        assert!(RULES.contains(text), "missing rule: {text}");
    }
}
