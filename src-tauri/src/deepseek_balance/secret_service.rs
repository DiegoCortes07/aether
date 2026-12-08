//! The Linux credential store: the Secret Service (GNOME Keyring, KWallet) over D-Bus through `keyring`, and nothing else.
//!
//! Without a desktop (SSH, a server, WSL with no D-Bus session) there is no Secret Service. Then a read finds nothing, so the
//! caller falls back to the process environment (`EnvFallback`), and a save says so in one fixed sentence that names the
//! variable to export. The key is never written to a file of AETHER, to SQLite, to a log or to stdout, and never part of an
//! error. libdbus would try to launch a bus when none is configured, which can stall, so no call is made unless a session bus
//! is there to answer (`session_bus_present`).

use super::KeyStore;
use std::ffi::OsString;
use std::path::Path;

/// Why a store call did not give an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// No daemon answers: no bus, or nobody owns the Secret Service name.
    NoService,
    /// The daemon is there but refuses (a locked collection, a dismissed prompt).
    Refused,
    Other,
}

/// The calls the store needs from the Secret Service; the real one is `Keyring`, tests use memory.
pub(super) trait Vault: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, Fault>;
    fn set(&self, account: &str, key: &str) -> Result<(), Fault>;
    fn clear(&self, account: &str) -> Result<(), Fault>;
}

/// The environment variable that stands in for the store of `account`.
pub(super) fn env_name(account: &str) -> &'static str {
    match account {
        "anthropic-api-key" => "ANTHROPIC_API_KEY",
        "openai-api-key" => "OPENAI_API_KEY",
        // A compat engine's account names its own variable in the registry row.
        other => crate::assistant::registry::ENGINES.iter()
            .find(|row| row.compat.is_some_and(|c| matches!(c.key, crate::assistant::registry::CompatKey::Store { account, .. } if account == other)))
            .and_then(|row| row.key_env)
            .unwrap_or("DEEPSEEK_API_KEY"),
    }
}

/// What a save says when there is no Secret Service. Fixed words: only the variable name changes with the key.
pub(super) fn no_service_sentence(env: &str) -> String {
    format!("No hay un servicio de secretos (Secret Service) en esta sesión; no se guardó nada. Exporta {env} en tu shell y vuelve a abrir aether.")
}

/// True when a session bus can be reached: `DBUS_SESSION_BUS_ADDRESS` is set, or `$XDG_RUNTIME_DIR/bus` exists.
pub(super) fn session_bus_present(var: impl Fn(&str) -> Option<OsString>, exists: impl Fn(&Path) -> bool) -> bool {
    if var("DBUS_SESSION_BUS_ADDRESS").is_some_and(|a| !a.is_empty()) {
        return true;
    }
    var("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).is_some_and(|d| exists(&Path::new(&d).join("bus")))
}

pub(super) struct Store<V> {
    account: &'static str,
    bus: Box<dyn Fn() -> bool + Send + Sync>,
    vault: V,
}

impl<V> Store<V> {
    pub(super) fn with(account: &'static str, bus: impl Fn() -> bool + Send + Sync + 'static, vault: V) -> Self {
        Self { account, bus: Box::new(bus), vault }
    }
}

impl Store<Keyring> {
    pub(super) fn system(account: &'static str) -> Self {
        Self::with(account, || session_bus_present(|k| std::env::var_os(k), |p| p.exists()), Keyring)
    }
}

impl<V: Vault> KeyStore for Store<V> {
    fn get(&self) -> Result<Option<String>, String> {
        if !(self.bus)() {
            return Ok(None);
        }
        match self.vault.get(self.account) {
            Ok(found) => Ok(found),
            Err(Fault::NoService) => Ok(None),
            Err(_) => Err("credential store unavailable".into()),
        }
    }
    fn set(&self, key: &str) -> Result<(), String> {
        if !(self.bus)() {
            return Err(no_service_sentence(env_name(self.account)));
        }
        self.vault.set(self.account, key).map_err(|fault| match fault {
            Fault::NoService => no_service_sentence(env_name(self.account)),
            _ => "could not save the key".to_owned(),
        })
    }
    fn clear(&self) -> Result<(), String> {
        if !(self.bus)() {
            return Ok(());
        }
        match self.vault.clear(self.account) {
            Ok(()) | Err(Fault::NoService) => Ok(()),
            Err(_) => Err("could not remove the key".into()),
        }
    }
}

/// The Secret Service through `keyring`. It is only called once a session bus is known to be there.
pub(super) struct Keyring;

impl Keyring {
    fn entry(account: &str) -> Result<keyring::Entry, Fault> {
        keyring::Entry::new(super::SERVICE, account).map_err(|_| Fault::NoService)
    }
}

fn fault(e: &keyring::Error) -> Fault {
    match e {
        keyring::Error::NoStorageAccess(_) => Fault::Refused,
        // A D-Bus failure: the bus is configured but nobody owns the Secret Service name, or it cannot be reached.
        keyring::Error::PlatformFailure(_) => Fault::NoService,
        _ => Fault::Other,
    }
}

impl Vault for Keyring {
    fn get(&self, account: &str) -> Result<Option<String>, Fault> {
        match Self::entry(account)?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(fault(&e)),
        }
    }
    fn set(&self, account: &str, key: &str) -> Result<(), Fault> {
        Self::entry(account)?.set_password(key).map_err(|e| fault(&e))
    }
    fn clear(&self, account: &str) -> Result<(), Fault> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(fault(&e)),
        }
    }
}

#[cfg(test)]
mod tests;
