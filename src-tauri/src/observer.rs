//! UI-independent store/callback composition; no worker or lifecycle ownership.
//!
//! Constructors only wrap the supplied stores and callbacks. They do not start
//! collectors, threads or model work. Desktop remains the observation owner.

use crate::collector::Sink;
use crate::store::EventStore;
use crate::usage::{UsageSink, UsageStore};
use std::sync::Arc;

/// Store each event before synchronously delivering it unchanged to the adapter.
/// Collector and native watchers share this path and the same bounded store.
pub fn event_sink(store: Arc<EventStore>, emit: Sink) -> Sink {
    Arc::new(move |event| {
        store.push(event.clone());
        emit(event);
    })
}

/// Replace the agent's latest usage before synchronously delivering the input.
/// Arrival order and missing-data semantics remain those of `UsageStore`.
pub fn usage_sink(store: Arc<UsageStore>, emit: UsageSink) -> UsageSink {
    Arc::new(move |usage| {
        store.set(usage.clone());
        emit(usage);
    })
}

#[cfg(test)]
mod tests;
