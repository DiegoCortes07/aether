//! What is left in DeepSeek, for the quota panel (T20f; S27, S13).
//!
//! The desktop shows the remaining DeepSeek balance in its usage cards; the terminal now does too. The observer does
//! not carry it (its usage reply holds plan windows, not money), so the terminal reads it itself with the very service
//! the desktop uses, `deepseek_balance::Service`: the key stays in the operating-system credential store, goes only in
//! the `Authorization` header of one request to DeepSeek's own host, and never reaches this module, the screen or a
//! log. What comes back is a `Report`: an amount and a currency, or one of a few fixed reason words. This is the one
//! exception to «no local usage producers» (L128): everything else on screen still comes through the observer.
//!
//! One background thread asks, never the interface: the first reading right away and then every `POLL`, like the
//! desktop's timer. The service reuses a good answer for two minutes, so the network sees a request every other poll
//! at most, and with no key stored it asks nothing. `AETHER_OFFLINE=1` answers «no key» without touching the store or
//! the network (`offline::guarded_balance`).
//!
//! Stop. Dropping the `Balance` wakes the thread, which ends at once unless a request is in flight; then it ends when
//! the request does (10 s at most). It is never joined, like the chat's turn thread: it owns the service and a slot,
//! writes to neither the terminal nor a file, and the process may exit under it.
use crate::deepseek_balance::{Report, Service};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// How often the balance is asked for: the desktop's own minute (`ui/app.js`, the usage timer).
pub(super) const POLL: Duration = Duration::from_secs(60);

pub(super) struct Balance {
    slot: Arc<Mutex<Option<Report>>>,
    /// Dropped with the `Balance`: the thread sees the channel close and ends.
    _stop: Sender<()>,
}

impl Balance {
    /// The real one: the key of the system credential store and DeepSeek's host, unless the process is offline.
    pub(super) fn system() -> Self {
        let service = Service::system();
        Self::start(POLL, move |now| crate::offline::guarded_balance(crate::offline::enabled(), &service, now, false))
    }

    /// Reads with `read` on a thread of its own, now and then every `every`, until this value is dropped. If the thread
    /// cannot be started the balance is simply never read.
    pub(super) fn start(every: Duration, read: impl Fn(u64) -> Report + Send + 'static) -> Self {
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let (stop, stopped) = channel::<()>();
        let out = slot.clone();
        let _ = std::thread::Builder::new().name("aether-balance".into()).spawn(move || loop {
            let report = read(crate::collector::now_ms());
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
            if !matches!(stopped.recv_timeout(every), Err(RecvTimeoutError::Timeout)) {
                break;
            }
        });
        Self { slot, _stop: stop }
    }

    /// The last reading; `None` until the first one comes back.
    pub(super) fn report(&self) -> Option<Report> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
