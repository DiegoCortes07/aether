use super::*;
use crate::deepseek_balance::{validate_key, EnvFallback};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const SECRET: &str = "ds-linux-secret-0123456789";
const OTHER: &str = "ds-environment-key-9876543210";

/// A Secret Service in memory; `down` makes every call answer with that fault. It counts the calls it received.
#[derive(Default, Clone)]
struct Memory {
    keys: Arc<Mutex<HashMap<String, String>>>,
    down: Arc<Mutex<Option<Fault>>>,
    calls: Arc<Mutex<usize>>,
}
impl Memory {
    fn answer(&self) -> Result<(), Fault> {
        *self.calls.lock().unwrap() += 1;
        self.down.lock().unwrap().map_or(Ok(()), Err)
    }
    fn calls(&self) -> usize { *self.calls.lock().unwrap() }
    fn down(&self, fault: Fault) { *self.down.lock().unwrap() = Some(fault); }
}
impl Vault for Memory {
    fn get(&self, account: &str) -> Result<Option<String>, Fault> {
        self.answer()?;
        Ok(self.keys.lock().unwrap().get(account).cloned())
    }
    fn set(&self, account: &str, key: &str) -> Result<(), Fault> {
        self.answer()?;
        self.keys.lock().unwrap().insert(account.to_owned(), key.to_owned());
        Ok(())
    }
    fn clear(&self, account: &str) -> Result<(), Fault> {
        self.answer()?;
        self.keys.lock().unwrap().remove(account);
        Ok(())
    }
}

fn store(bus: bool, vault: &Memory) -> Store<Memory> {
    Store::with("deepseek-api-key", move || bus, vault.clone())
}

fn env_of(value: Option<&'static str>) -> impl Fn(&str) -> Option<String> + Send + Sync + 'static {
    move |name| if name == "DEEPSEEK_API_KEY" { value.map(str::to_owned) } else { None }
}

// ---------- the session bus check: a pure function of the environment ----------

fn bus_with(vars: &[(&str, &str)], existing: &[&str]) -> bool {
    let vars: HashMap<String, OsString> = vars.iter().map(|(k, v)| ((*k).to_owned(), OsString::from(*v))).collect();
    let existing: Vec<std::path::PathBuf> = existing.iter().map(std::path::PathBuf::from).collect();
    session_bus_present(|k| vars.get(k).cloned(), |p| existing.iter().any(|e| e == p))
}

#[test]
fn a_session_bus_is_there_when_the_address_is_set_or_the_runtime_socket_exists() {
    assert!(bus_with(&[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")], &[]));
    assert!(bus_with(&[("XDG_RUNTIME_DIR", "/run/user/1000")], &["/run/user/1000/bus"]));
    assert!(bus_with(&[("DBUS_SESSION_BUS_ADDRESS", ""), ("XDG_RUNTIME_DIR", "/run/user/1000")], &["/run/user/1000/bus"]));
}

#[test]
fn no_session_bus_without_an_address_or_a_runtime_socket() {
    assert!(!bus_with(&[], &[]));
    assert!(!bus_with(&[("DBUS_SESSION_BUS_ADDRESS", "")], &[]));
    assert!(!bus_with(&[("XDG_RUNTIME_DIR", "/run/user/1000")], &[]));
    assert!(!bus_with(&[("XDG_RUNTIME_DIR", "")], &["bus"]));
}

// ---------- source order: Secret Service first, then the environment ----------

#[test]
fn the_secret_service_answers_before_the_environment() {
    let vault = Memory::default();
    vault.keys.lock().unwrap().insert("deepseek-api-key".into(), SECRET.into());
    let both = EnvFallback::new(store(true, &vault), env_of(Some(OTHER)));
    assert_eq!(both.get(), Ok(Some(SECRET.to_owned())));
}

#[test]
fn an_empty_secret_service_falls_back_to_the_environment() {
    let vault = Memory::default();
    let both = EnvFallback::new(store(true, &vault), env_of(Some(OTHER)));
    assert_eq!(both.get(), Ok(Some(OTHER.to_owned())));
    assert_eq!(vault.calls(), 1, "the Secret Service was asked first");
    assert_eq!(EnvFallback::new(store(true, &vault), env_of(None)).get(), Ok(None));
}

#[test]
fn without_a_bus_the_secret_service_is_never_asked_and_the_environment_answers() {
    let vault = Memory::default();
    let both = EnvFallback::new(store(false, &vault), env_of(Some(OTHER)));
    assert_eq!(both.get(), Ok(Some(OTHER.to_owned())));
    assert_eq!(vault.calls(), 0, "no call is made while no bus can answer, so nothing can stall");
}

#[test]
fn a_bus_with_nobody_on_the_secret_service_name_reads_as_empty_and_the_environment_answers() {
    let vault = Memory::default();
    vault.down(Fault::NoService);
    assert_eq!(EnvFallback::new(store(true, &vault), env_of(Some(OTHER))).get(), Ok(Some(OTHER.to_owned())));
}

#[test]
fn a_locked_secret_service_is_an_error_not_a_silent_miss() {
    let vault = Memory::default();
    vault.down(Fault::Refused);
    assert_eq!(store(true, &vault).get(), Err("credential store unavailable".to_owned()));
}

// ---------- saving ----------

#[test]
fn a_save_without_a_bus_says_there_is_no_secret_service_and_names_the_variable() {
    for (account, name) in [("deepseek-api-key", "DEEPSEEK_API_KEY"), ("anthropic-api-key", "ANTHROPIC_API_KEY"), ("openai-api-key", "OPENAI_API_KEY")] {
        let vault = Memory::default();
        let err = Store::with(account, || false, vault.clone()).set(SECRET).unwrap_err();
        assert_eq!(err, format!("No hay un servicio de secretos (Secret Service) en esta sesión; no se guardó nada. Exporta {name} en tu shell y vuelve a abrir aether."));
        assert!(!err.contains(SECRET), "the key is never part of an error");
        assert_eq!(vault.calls(), 0);
        assert!(vault.keys.lock().unwrap().is_empty());
    }
}

#[test]
fn a_save_where_the_bus_has_no_secret_service_gives_the_same_sentence() {
    let vault = Memory::default();
    vault.down(Fault::NoService);
    let err = store(true, &vault).set(SECRET).unwrap_err();
    assert_eq!(err, no_service_sentence("DEEPSEEK_API_KEY"));
    assert!(!err.contains(SECRET));
}

#[test]
fn a_save_refused_by_a_locked_service_keeps_the_generic_words() {
    let vault = Memory::default();
    vault.down(Fault::Refused);
    assert_eq!(store(true, &vault).set(SECRET), Err("could not save the key".to_owned()));
}

#[test]
fn a_saved_key_is_read_back_and_cleared_through_the_secret_service_only() {
    let vault = Memory::default();
    let s = store(true, &vault);
    s.set(validate_key(SECRET).unwrap().as_str()).unwrap();
    assert_eq!(s.get(), Ok(Some(SECRET.to_owned())));
    s.clear().unwrap();
    assert_eq!(s.get(), Ok(None));
    // Clearing with no bus has nothing to remove and never calls out.
    let calls = vault.calls();
    assert_eq!(store(false, &vault).clear(), Ok(()));
    assert_eq!(vault.calls(), calls);
}

#[test]
fn the_environment_name_follows_the_account() {
    assert_eq!(env_name("deepseek-api-key"), "DEEPSEEK_API_KEY");
    assert_eq!(env_name("anthropic-api-key"), "ANTHROPIC_API_KEY");
    assert_eq!(env_name("openai-api-key"), "OPENAI_API_KEY");
}

#[test]
fn the_sentence_starts_with_the_words_the_panel_recognises() {
    assert!(no_service_sentence("OPENAI_API_KEY").starts_with(crate::deepseek_balance::NO_SERVICE_PREFIX));
}

#[test]
fn each_account_names_its_own_variable() {
    assert_eq!(env_name("openrouter-api-key"), "OPENROUTER_API_KEY");
    assert_eq!(env_name("openai-api-key"), "OPENAI_API_KEY");
    assert_eq!(env_name("deepseek-api-key"), "DEEPSEEK_API_KEY");
    for (account, var) in [("groq-api-key", "GROQ_API_KEY"), ("kimi-api-key", "MOONSHOT_API_KEY"), ("zai-api-key", "ZAI_API_KEY"), ("gemini-api-key", "GEMINI_API_KEY")] { assert_eq!(env_name(account), var, "{account}"); }
}
