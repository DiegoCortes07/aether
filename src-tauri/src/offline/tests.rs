use super::*;
use crate::deepseek_balance::KeyStore;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// A base that is allowed under `cfg(test)` and would never answer.
const DEAD_BASE: &str = "http://127.0.0.1:9";

/// Any use of the store is a failure: offline must not touch it.
struct PanicStore;
impl KeyStore for PanicStore {
    fn get(&self) -> Result<Option<String>, String> { panic!("offline touched the key store (get)") }
    fn set(&self, _: &str) -> Result<(), String> { panic!("offline touched the key store (set)") }
    fn clear(&self) -> Result<(), String> { panic!("offline touched the key store (clear)") }
}

/// Counts `get` calls and answers a fixed result.
struct CountingStore {
    gets: Arc<AtomicUsize>,
    answer: Result<Option<String>, String>,
}
impl KeyStore for CountingStore {
    fn get(&self) -> Result<Option<String>, String> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        self.answer.clone()
    }
    fn set(&self, _: &str) -> Result<(), String> { Ok(()) }
    fn clear(&self) -> Result<(), String> { Ok(()) }
}

fn counting(answer: Result<Option<String>, String>) -> (Service, Arc<AtomicUsize>) {
    let gets = Arc::new(AtomicUsize::new(0));
    let service = Service::new(Box::new(CountingStore { gets: gets.clone(), answer }), DEAD_BASE);
    (service, gets)
}

#[test]
fn only_exactly_one_turns_the_switch_on() {
    assert!(enabled_from(Some("1")));
    for off in [None, Some(""), Some("0"), Some("true"), Some("yes"), Some(" 1"), Some("1 "), Some("01"), Some("11")] {
        assert!(!enabled_from(off), "{off:?}");
    }
}

#[test]
fn offline_answers_no_key_without_touching_the_store() {
    let service = Service::new(Box::new(PanicStore), DEAD_BASE);
    assert_eq!(guarded_balance(true, &service, 1_000, false), Report::NoKey);
    assert_eq!(guarded_balance(true, &service, 2_000, true), Report::NoKey);
}

#[test]
fn online_goes_through_the_service_and_offline_never_does() {
    let (service, gets) = counting(Ok(None));
    assert_eq!(guarded_balance(true, &service, 1, false), Report::NoKey);
    assert_eq!(guarded_balance(true, &service, 2, true), Report::NoKey);
    assert_eq!(gets.load(Ordering::SeqCst), 0, "offline read the store");

    assert_eq!(guarded_balance(false, &service, 3, false), Report::NoKey);
    assert_eq!(gets.load(Ordering::SeqCst), 1, "online must read the store exactly once");
}

#[test]
fn online_keeps_the_service_behaviour_unchanged() {
    let (service, gets) = counting(Err("x".into()));
    assert_eq!(guarded_balance(false, &service, 1, false), Report::Error { reason: "store".into() });
    assert_eq!(gets.load(Ordering::SeqCst), 1);
}

#[test]
fn the_public_variable_name_is_aether_offline() {
    assert_eq!(VAR, "AETHER_OFFLINE");
}
