//! Cached diagnostics only: no project, memory content, events or provider state.
use super::*;
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(30);
pub(crate) struct Status {
    state: &'static str,
    checked: Option<Instant>,
    running: bool,
    #[cfg(test)]
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Default for Status {
    fn default() -> Self { Self { state: "unavailable", checked: None, running: false, #[cfg(test)] worker: None } }
}

impl Aether {
    /// Returns immediately with a snapshot. At most one probe per cache can run, even if a custom client stalls.
    /// Real Engram probes have a three-second transport deadline; a stuck custom client cannot flood threads.
    pub fn memory_status(&self) -> &'static str {
        let clients = self.memory_client.lock().unwrap();
        let cache = self.memory_status.lock().unwrap().clone();
        let client = clients.clone();
        drop(clients);
        let mut status = cache.lock().unwrap();
        let Some(client) = client else { return "unavailable" };
        if !status.running && status.checked.is_none_or(|at| at.elapsed() >= REFRESH) {
            status.running = true;
            if status.checked.is_none() { status.state = "unknown"; }
            let worker_cache = cache.clone();
            let spawned = std::thread::Builder::new().name("engram-health".into()).spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| client.health()));
                let state = match result {
                    Ok(Ok(())) => "available",
                    Ok(Err(engram::Failure::Offline)) => "offline",
                    _ => "unavailable",
                };
                let mut status = worker_cache.lock().unwrap();
                status.state = state;
                status.checked = Some(Instant::now());
                status.running = false;
            });
            #[cfg(test)]
            let spawned = spawned.map(|worker| { status.worker = Some(worker); });
            if spawned.is_err() {
                status.state = "unavailable";
                status.checked = Some(Instant::now());
                status.running = false;
            }
        }
        status.state
    }

    /// Deterministic test barrier: callers release their gated fake before joining.
    #[cfg(test)]
    pub(crate) fn finish_memory_probe(&self) {
        if let Some(worker) = self.take_memory_probe() { worker.join().unwrap(); }
    }

    #[cfg(test)]
    pub(crate) fn take_memory_probe(&self) -> Option<std::thread::JoinHandle<()>> {
        let cache = self.memory_status.lock().unwrap().clone();
        let worker = cache.lock().unwrap().worker.take();
        worker
    }

    #[cfg(test)]
    pub(crate) fn expire_memory_status(&self) {
        let cache = self.memory_status.lock().unwrap().clone();
        cache.lock().unwrap().checked = Some(Instant::now() - REFRESH);
    }

    pub fn memory_status_label(&self) -> String {
        let word = match self.memory_status() {
            "available" => "disponible", "offline" => "sin conexión",
            "unknown" => "comprobando", _ => "no disponible",
        };
        format!("Engram 127.0.0.1:7437 · {word}")
    }

    pub(in crate::aether) fn memory_status_tool(&self, call: &Call) -> ToolOutcome {
        let mut value = json!({"origin":"engram:health", "kind":"diagnostic", "endpoint":"127.0.0.1:7437"});
        if !call.args.as_object().is_some_and(|args| args.is_empty()) {
            value["state"] = json!("refused");
            value["reason"] = json!("memory_status solo admite args vacío");
        } else { value["state"] = json!(self.memory_status()); }
        ToolOutcome::Result(value.to_string())
    }
}
