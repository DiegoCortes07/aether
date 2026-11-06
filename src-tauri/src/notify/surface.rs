//! The real toast surface: Tauri's native notification, the main window's state, the tray mute and the audit log.
use super::{Surface, Toast};
use crate::persistence::{AuditEntry, Memory};
use crate::tray;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

pub struct TauriSurface {
    app: AppHandle,
    memory: Option<Arc<Memory>>,
}

impl TauriSurface {
    pub fn new(app: AppHandle, memory: Option<Arc<Memory>>) -> TauriSurface { TauriSurface { app, memory } }
}

impl Surface for TauriSurface {
    fn in_view(&self) -> bool {
        self.app.get_webview_window(tray::MAIN_WINDOW).is_some_and(|w| {
            w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
        })
    }

    fn muted_until_ms(&self) -> u64 {
        self.app.try_state::<tray::TrayState>().map_or(0, |state| state.muted_until())
    }

    fn show(&self, toast: &Toast) -> Result<(), String> {
        self.app.notification().builder().title(&toast.title).body(&toast.body).show().map_err(|e| e.to_string())
    }

    fn record(&self, toast: &Toast, shown: bool) {
        let Some(memory) = &self.memory else { return };
        let payload = serde_json::json!({ "title": toast.title, "body": toast.body, "grouped": toast.grouped }).to_string();
        let _ = memory.audit_insert(&AuditEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: crate::collector::now_ms(),
            action_kind: "notification_sent".into(),
            target_session: None,
            payload,
            approved_by_user: false,
            execution_status: if shown { "ok" } else { "failed" }.into(),
        });
    }
}
