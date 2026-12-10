//! What is left in DeepSeek, for the quota panel (T20f; S27, S13).
//!
//! The quota panel shows the remaining DeepSeek balance. The observer does not carry it (its usage reply holds plan
//! windows, not money), so the terminal reads it itself with `deepseek_balance::Service`: the key stays in the operating-system credential store, goes only in
//! the `Authorization` header of one request to DeepSeek's own host, and never reaches this module, the screen or a
//! log. What comes back is a `Report`: an amount and a currency, or one of a few fixed reason words. This is the one
//! exception to «no local usage producers» (L128): everything else on screen still comes through the observer.
//!
//! One background thread asks, never the interface: the first reading right away and then every `POLL`.
//! The service reuses a good answer for two minutes, so the network sees a request every other poll
//! at most, and with no key stored it asks nothing. `AETHER_OFFLINE=1` answers «no key» without touching the store or
//! the network (`offline::guarded_balance`).
//!
//! Refresh. A saved key (`/key deepseek`) calls `refresh`: the thread reads at once with the service cache bypassed.
//!
//! OpenCode Go. The same thread reads the OpenCode Go subscription's usage (`Balance::opencode_go`, a
//! `Balance<opencode_go_usage::Report>`): the key `/key opencode-go` saved, OpenCode's documented usage endpoint, the
//! same minute and the same offline rule; a saved key calls `refresh_opencode_go`.
//!
//! Stop. Dropping the `Balance` wakes the thread, which ends at once unless a request is in flight; then it ends when
//! the request does (10 s at most). It is never joined, like the chat's turn thread: it owns the service and a slot,
//! writes to neither the terminal nor a file, and the process may exit under it.
use crate::deepseek_balance::{Report, Service};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// How often the balance is asked for: once a minute.
pub(super) const POLL: Duration = Duration::from_secs(60);

/// The wake channel of the live `Balance::system()`, so the loop can refresh it without owning the session.
static SYSTEM: Mutex<Option<Weak<Sender<Wake>>>> = Mutex::new(None);
/// The same for the live `Balance::opencode_go()`.
static OPENCODE_GO: Mutex<Option<Weak<Sender<Wake>>>> = Mutex::new(None);

/// Refreshes the live system balance, if there is one (after a saved key). Nothing happens when it is gone.
pub(super) fn refresh_system() {
    refresh(&SYSTEM);
}

/// Refreshes the live OpenCode Go reading, if there is one (after `/key opencode-go` saved a key).
pub(super) fn refresh_opencode_go() {
    refresh(&OPENCODE_GO);
}

fn refresh(registry: &Mutex<Option<Weak<Sender<Wake>>>>) {
    let wake = registry.lock().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(Weak::upgrade);
    if let Some(wake) = wake {
        let _ = wake.send(Wake::Refresh);
    }
}

/// What the thread is told besides the clock.
enum Wake {
    /// Read now, bypassing the service's cache: a new key was saved (S11, the panel reflects it on the next redraw).
    Refresh,
}

/// A reading made on a thread of its own: DeepSeek's balance (`Report`, the default) or OpenCode Go's usage.
pub(super) struct Balance<R = Report> {
    slot: Arc<Mutex<Option<R>>>,
    /// Dropped with the `Balance`: the thread sees the channel close and ends.
    wake: Arc<Sender<Wake>>,
}

impl Balance<Report> {
    /// The real one: the key of the system credential store and DeepSeek's host, unless the process is offline.
    pub(super) fn system() -> Self {
        let service = Service::system();
        let balance = Self::start_forced(POLL, move |now, force| crate::offline::guarded_balance(crate::offline::enabled(), &service, now, force));
        // Weak, so the registry never keeps the thread alive: dropping the `Balance` still ends it.
        *SYSTEM.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::downgrade(&balance.wake));
        balance
    }
}

impl Balance<crate::opencode_go_usage::Report> {
    /// OpenCode Go's usage, read like DeepSeek's balance: the key `/key opencode-go` saved in the credential store and
    /// OpenCode's documented usage endpoint, every `POLL` (a good answer is reused for two minutes), unless offline.
    pub(super) fn opencode_go() -> Self {
        let service = crate::opencode_go_usage::Service::system();
        let reading = Self::start_forced(POLL, move |now, force| crate::opencode_go_usage::guarded(crate::offline::enabled(), &service, now, force));
        *OPENCODE_GO.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::downgrade(&reading.wake));
        reading
    }
}

impl<R: Clone + Send + 'static> Balance<R> {
    /// Reads with `read` on a thread of its own, now and then every `every`, until this value is dropped. If the thread
    /// cannot be started the balance is simply never read.
    #[cfg(test)]
    pub(super) fn start(every: Duration, read: impl Fn(u64) -> R + Send + 'static) -> Self {
        Self::start_forced(every, move |now, _| read(now))
    }

    /// `start` whose reader also learns whether the reading is forced: true only for the one a `refresh` asks for.
    pub(super) fn start_forced(every: Duration, read: impl Fn(u64, bool) -> R + Send + 'static) -> Self {
        let slot: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
        let (wake, woken) = channel::<Wake>();
        let out = slot.clone();
        let _ = std::thread::Builder::new().name("aether-balance".into()).spawn(move || {
            let mut force = false;
            loop {
                let report = read(crate::collector::now_ms(), force);
                *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
                match woken.recv_timeout(every) {
                    Err(RecvTimeoutError::Timeout) => force = false,
                    Ok(Wake::Refresh) => force = true,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self { slot, wake: Arc::new(wake) }
    }

    /// Asks for a reading right now with the cache bypassed (after `/key deepseek` saved a key).
    #[cfg(test)]
    pub(super) fn refresh(&self) {
        let _ = self.wake.send(Wake::Refresh);
    }

    /// The last reading; `None` until the first one comes back.
    pub(super) fn report(&self) -> Option<R> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
