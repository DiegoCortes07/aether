//! Background residency, pure decisions only: whether closing the window hides it or exits, what the OS login
//! entry needs, and how long notifications stay muted. Nothing here touches a window, a tray icon or the OS.
use crate::persistence::ResidencySettings;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// The label of the one window the tray brings back.
pub const MAIN_WINDOW: &str = "main";
const TRAY_ID: &str = "aether";
const MENU_OPEN: &str = "tray-open";
const MENU_MUTE: &str = "tray-mute";
const MENU_QUIT: &str = "tray-quit";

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
    /// The instant the current mute ends (0 when the user never muted).
    pub fn muted_until(&self) -> u64 { self.muted_until.load(Ordering::SeqCst) }
}

/// What an exit request should do given how far the shutdown has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownStep {
    /// The first request: run the whole shutdown.
    Begin,
    /// A shutdown is already running: keep the process alive until it finishes.
    Wait,
    /// The shutdown is over: let the process exit.
    Exit,
}

/// Lets only one exit request run the shutdown. The tray's Salir, a second `--quit` and the window can all ask
/// to exit; a repeated request during the join must not end the process before the workers and the Codex child stop.
pub struct ShutdownGate(AtomicU8);

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const OVER: u8 = 2;

impl ShutdownGate {
    pub const fn new() -> Self { Self(AtomicU8::new(IDLE)) }
    pub fn request(&self) -> ShutdownStep {
        match self.0.compare_exchange(IDLE, RUNNING, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => ShutdownStep::Begin,
            Err(RUNNING) => ShutdownStep::Wait,
            Err(_) => ShutdownStep::Exit,
        }
    }

    /// Marks the running shutdown as over. Without a running one it changes nothing.
    pub fn finished(&self) {
        let _ = self.0.compare_exchange(RUNNING, OVER, Ordering::SeqCst, Ordering::SeqCst);
    }
}

pub static SHUTDOWN: ShutdownGate = ShutdownGate::new();

/// Tells the browser engine whether the page is on screen. Hiding the window alone leaves the page "visible" to
/// WebView2 (`document.hidden` stays false), so its timers and animations would keep running for nobody.
#[cfg(windows)]
pub fn set_page_visible(window: &tauri::WebviewWindow, visible: bool) {
    let _ = window.with_webview(move |webview| {
        // SAFETY: a plain COM call on this window's WebView2 controller, made on the thread `with_webview` runs on.
        unsafe { let _ = webview.controller().SetIsVisible(visible); }
    });
}

#[cfg(not(windows))]
pub fn set_page_visible(_window: &tauri::WebviewWindow, _visible: bool) {}

/// Hides the main window into the tray and lets the page know it is no longer on screen.
pub fn hide_main(window: &tauri::WebviewWindow) {
    let _ = window.hide();
    set_page_visible(window, false);
}

/// Shows, restores and focuses the main window.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        set_page_visible(&window, true);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Builds the tray icon with its menu (Abrir, Silenciar 1 h, Salir) and says whether it works. A tray
/// that cannot be built returns false, and then closing the window really closes the app.
pub fn install(app: &AppHandle) -> bool {
    let build = || -> tauri::Result<()> {
        let open = MenuItem::with_id(app, MENU_OPEN, "Abrir", true, None::<&str>)?;
        let mute = MenuItem::with_id(app, MENU_MUTE, "Silenciar 1 h", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, MENU_QUIT, "Salir", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &mute, &quit])?;
        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .tooltip("Aether")
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| match event.id.as_ref() {
                MENU_OPEN => show_main(app),
                MENU_MUTE => {
                    if let Some(state) = app.try_state::<TrayState>() { state.mute(crate::collector::now_ms()); }
                }
                MENU_QUIT => app.exit(0),
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                    show_main(tray.app_handle());
                }
            });
        if let Some(icon) = app.default_window_icon() { builder = builder.icon(icon.clone()); }
        builder.build(app)?;
        Ok(())
    };
    match build() {
        Ok(()) => true,
        Err(error) => {
            eprintln!("tray: not available ({error}); closing the window will close the app");
            false
        }
    }
}

#[cfg(test)]
mod tests;
