//! Background residency, pure decisions only: whether closing the window hides it or exits, what the OS login
//! entry needs, and how long notifications stay muted. Nothing here touches a window, a tray icon or the OS.
use crate::persistence::ResidencySettings;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// How long "silence for one hour" lasts.
pub const MUTE_MS: u64 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOrigin { WindowClose, Quit }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction { Hide, Exit }

/// Hide only for a user window-close with the setting on AND a working tray; every other combination exits
/// (it fails OPEN: without a functional tray the window must be able to close).
pub fn close_policy(settings: &ResidencySettings, tray_ready: bool, origin: CloseOrigin) -> CloseAction {
    if origin == CloseOrigin::WindowClose && settings.close_to_tray && tray_ready { CloseAction::Hide } else { CloseAction::Exit }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartChange { Enable, Disable }

/// What to do to make the OS login entry match the wanted setting; None when it already matches.
pub fn autostart_change(registered: bool, wanted: bool) -> Option<AutostartChange> {
    match (registered, wanted) {
        (false, true) => Some(AutostartChange::Enable),
        (true, false) => Some(AutostartChange::Disable),
        _ => None,
    }
}

/// Silence for one hour: the instant until which notifications are muted, saturating on overflow.
pub fn muted_until(now_ms: u64) -> u64 {
    now_ms.saturating_add(MUTE_MS)
}

/// Whether notifications are muted at `now_ms` for a mute that lasts until `until_ms` (muted strictly before the end).
pub fn is_muted(now_ms: u64, until_ms: u64) -> bool {
    now_ms < until_ms
}

/// The command-line flag that asks the running instance to quit.
pub const QUIT_FLAG: &str = "--quit";

/// Whether the arguments (the program path first) ask to quit.
pub fn is_quit_request<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().skip(1).any(|a| a.as_ref() == QUIT_FLAG)
}

/// What the tray and its menu share with the rest of the app. It starts not ready and not muted, so a
/// tray that never came up lets the window close and nothing is silenced.
#[derive(Default)]
pub struct TrayState {
    ready: AtomicBool,
    muted_until: AtomicU64,
}

impl TrayState {
    pub fn set_ready(&self, ready: bool) { self.ready.store(ready, Ordering::SeqCst); }
    pub fn is_ready(&self) -> bool { self.ready.load(Ordering::SeqCst) }
    /// Mutes for one hour from `now_ms` and returns the instant the mute ends.
    pub fn mute(&self, now_ms: u64) -> u64 {
        let until = muted_until(now_ms);
        self.muted_until.store(until, Ordering::SeqCst);
        until
    }
    pub fn muted(&self, now_ms: u64) -> bool { is_muted(now_ms, self.muted_until.load(Ordering::SeqCst)) }
}

#[cfg(test)]
mod tests;
