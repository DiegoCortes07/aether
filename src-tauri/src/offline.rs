//! `AETHER_OFFLINE=1`: a switch for the smoke test, so the real app can be launched without reaching the
//! network or the user's stored DeepSeek key.

use crate::deepseek_balance::{Report, Service};

/// Name of the environment variable the smoke script sets. Part of the public contract.
pub const VAR: &str = "AETHER_OFFLINE";

/// True only when the variable holds exactly "1".
pub fn enabled_from(raw: Option<&str>) -> bool {
    raw == Some("1")
}

/// Reads AETHER_OFFLINE from the process environment.
pub fn enabled() -> bool {
    enabled_from(std::env::var(VAR).ok().as_deref())
}

/// The DeepSeek balance for the window: offline answers `Report::NoKey` WITHOUT reading the key store and
/// without any network; online it is exactly `service.report(now_ms, force)`.
pub fn guarded_balance(offline: bool, service: &Service, now_ms: u64, force: bool) -> Report {
    if offline {
        return Report::NoKey;
    }
    service.report(now_ms, force)
}

#[cfg(test)]
mod tests;
