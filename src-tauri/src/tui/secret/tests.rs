use super::*;
use crate::deepseek_balance::KeyStore;
use std::sync::{Arc, Mutex};

/// A synthetic credential: it must never show up anywhere but inside the fake store.
pub(in crate::tui) const MARKER: &str = "sk-syntheticMarker123456";

/// The credential store of the tests. The real OS store is never touched.
#[derive(Default)]
pub(in crate::tui) struct FakeStore {
    pub value: Mutex<Option<String>>,
    pub fail: bool,
}
impl FakeStore {
    pub(in crate::tui) fn failing() -> Arc<Self> {
        Arc::new(Self { value: Mutex::default(), fail: true })
    }
    pub(in crate::tui) fn saved(&self) -> Option<String> {
        self.value.lock().unwrap().clone()
    }
}
impl KeyStore for Arc<FakeStore> {
    fn get(&self) -> Result<Option<String>, String> { Ok(self.saved()) }
    fn set(&self, key: &str) -> Result<(), String> {
        if self.fail { return Err("could not save the key".into()); }
        *self.value.lock().unwrap() = Some(key.to_owned());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> { *self.value.lock().unwrap() = None; Ok(()) }
}

#[test]
fn debug_never_shows_the_text_or_its_length() {
    let mut secret = Secret::default();
    secret.push_str(MARKER);
    let shown = format!("{secret:?} {:#?}", secret);
    assert!(!shown.contains(MARKER) && !shown.contains("sk-") && !shown.contains(&MARKER.len().to_string()), "{shown}");
    assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
}

#[test]
fn it_draws_one_bullet_per_character_and_drops_control_characters() {
    let mut secret = Secret::default();
    secret.push_str("ab\ncd\u{1b}é");
    assert_eq!(secret.bullets(), "•••••");
    assert_eq!(secret.expose(), "abcdé");
    secret.pop();
    secret.pop();
    assert_eq!(secret.expose(), "abc");
}

#[test]
fn wipe_clears_it_and_an_empty_one_has_no_bullets() {
    let mut secret = Secret::default();
    secret.push_str(MARKER);
    secret.wipe();
    assert!(secret.is_empty() && secret.bullets().is_empty() && secret.expose().is_empty());
}

#[test]
fn it_stops_growing_at_its_cap() {
    let mut secret = Secret::default();
    secret.push_str(&"a".repeat(1000));
    assert_eq!(secret.bullets().chars().count(), 256);
}
