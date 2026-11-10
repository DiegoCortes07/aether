//! Tauri-free native worker ownership; capture assembly constructs the workers.
//! Stop/join ordering and the nonblocking Drop reaper match the desktop lifecycle.

use crate::{
    agent_feed, agy_usage, agy_watcher, claude_oauth_usage, codex_usage,
    codex_watcher, monitor, opencode_usage, opencode_watcher,
};
use std::sync::Arc;

pub(crate) struct NativeWorkers {
    pub(crate) agy: Arc<agy_watcher::AgyWatcher>,
    pub(crate) opencode: Arc<opencode_watcher::OpenCodeWatcher>,
    pub(crate) codex: Arc<codex_watcher::CodexWatcher>,
    /// Derived agent evidence fed in the background; `None` when local memory could not be opened.
    pub(crate) feed: Option<agent_feed::worker::FeedWorker>,
    pub(crate) handles: Vec<std::thread::JoinHandle<()>>,
    pub(crate) oauth: Option<claude_oauth_usage::Worker>,
    pub(crate) codex_usage: Option<codex_usage::Worker>,
    pub(crate) ticker: Option<monitor::Ticker>,
}
impl NativeWorkers {
    pub(crate) fn stop(&self) {
        self.agy.stop();
        self.opencode.stop();
        self.codex.stop();
        opencode_usage::stop();
        agy_usage::stop();
        if let Some(feed) = &self.feed { feed.stop(); }
        if let Some(oauth) = &self.oauth { oauth.stop(); }
        if let Some(codex) = &self.codex_usage { codex.stop(); }
        if let Some(ticker) = &self.ticker { ticker.stop(); }
    }
    pub(crate) fn join(&mut self) {
        if let Some(mut feed) = self.feed.take() { feed.stop_and_join(); }
        if let Some(oauth) = self.oauth.take() { let _ = oauth.join(); }
        if let Some(codex) = self.codex_usage.take() { let _ = codex.join(); }
        if let Some(ticker) = self.ticker.take() { let _ = ticker.join(); }
        for handle in self.handles.drain(..) { let _ = handle.join(); }
    }
}
impl Drop for NativeWorkers {
    fn drop(&mut self) {
        self.stop();
        let handles = std::mem::take(&mut self.handles);
        let mut feed = self.feed.take();
        let oauth = self.oauth.take();
        let ticker = self.ticker.take();
        let codex_usage = self.codex_usage.take();
        if !handles.is_empty() || feed.is_some() || oauth.is_some() || ticker.is_some() || codex_usage.is_some() {
            // Also covers setup/build unwinding without blocking the UI thread.
            std::thread::spawn(move || {
                if let Some(feed) = feed.as_mut() { feed.stop_and_join(); }
                if let Some(oauth) = oauth { let _ = oauth.join(); }
                if let Some(codex) = codex_usage { let _ = codex.join(); }
                if let Some(ticker) = ticker { let _ = ticker.join(); }
                for h in handles { let _ = h.join(); }
            });
        }
    }
}
