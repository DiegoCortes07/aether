//! Synchronous tool calls run on the envelope or the per-turn bridge thread.
//! Scope a single deadline to that call (including MCP startup and discovery)
//! without changing standalone commands, background jobs or server settings.
use std::cell::RefCell;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

struct Budget { deadline: Instant, stop: Arc<AtomicBool>, own_tree: bool }

thread_local! {
    static ACTIVE: RefCell<Option<Budget>> = const { RefCell::new(None) };
}

pub(crate) fn bounded<R>(timeout: Duration, stop: &Arc<AtomicBool>, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Budget>);
    impl Drop for Restore {
        fn drop(&mut self) { ACTIVE.replace(self.0.take()); }
    }
    let budget = Budget { deadline: Instant::now() + remaining(timeout), stop: stop.clone(), own_tree: owns_tree() };
    let _restore = Restore(ACTIVE.replace(Some(budget)));
    run()
}

pub(crate) fn remaining(default: Duration) -> Duration {
    ACTIVE.with(|slot| slot.borrow().as_ref().map_or(default, |b| default.min(b.deadline.saturating_duration_since(Instant::now()))))
}

pub(crate) fn cancelled() -> bool {
    ACTIVE.with(|slot| slot.borrow().as_ref().is_some_and(|b| b.stop.load(Ordering::SeqCst)))
}

/// A confirmed multi-command job has its own stop button. Each command keeps
/// its normal shorter deadline, and must not leave its helpers running.
pub(crate) fn supervised<R>(stop: &Arc<AtomicBool>, run: impl FnOnce() -> R) -> R {
    bounded(Duration::from_secs(24 * 60 * 60), stop, || {
        ACTIVE.with(|slot| slot.borrow_mut().as_mut().unwrap().own_tree = true);
        run()
    })
}

pub(crate) fn owns_tree() -> bool {
    ACTIVE.with(|slot| slot.borrow().as_ref().is_some_and(|b| b.own_tree))
}

#[cfg(test)]
#[test]
fn a_supervised_stop_is_scoped_to_the_operation_not_the_chat_turn() {
    let stop = Arc::new(AtomicBool::new(false));
    assert!(!owns_tree());
    supervised(&stop, || {
        assert!(owns_tree() && !cancelled());
        stop.store(true, Ordering::SeqCst);
        assert!(cancelled());
    });
    assert!(!owns_tree() && !cancelled());
}

pub(crate) fn poll(left: Duration) -> Duration {
    ACTIVE.with(|slot| if slot.borrow().is_some() { left.min(Duration::from_millis(40)) } else { left })
}
