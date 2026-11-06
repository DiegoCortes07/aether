//! In-memory copy of the per-project verify opt-in, so the `Enabled` predicate on the event path never does I/O.
// No production caller until P2-6 wires the verify flow; the tests exercise every item.
#![allow(dead_code)]
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::persistence::verify_config::VerifyConfig;
use crate::persistence::Memory;

/// Enabled projects (`norm`-alized) and the confirmed command to run for each.
#[derive(Default)]
pub struct Config {
    pub(super) inner: RwLock<HashMap<String, String>>,
}

impl Config {
    pub fn new() -> Config { Config::default() }

    /// Replaces everything with the enabled rows of `memory`; a read error keeps the previous content.
    pub fn load(&self, memory: &Memory) {
        let Ok(rows) = memory.verify_config_list() else { return };
        let fresh: HashMap<String, String> = rows.into_iter().filter(|c| c.enabled)
            .map(|c| (crate::assistant::norm(&c.project), c.command)).collect();
        *self.inner.write().unwrap_or_else(|p| p.into_inner()) = fresh;
    }

    /// Applies one stored change immediately: inserts or replaces when enabled, removes otherwise.
    pub fn apply(&self, c: &VerifyConfig) {
        let key = crate::assistant::norm(&c.project);
        let mut map = self.inner.write().unwrap_or_else(|p| p.into_inner());
        if c.enabled { map.insert(key, c.command.clone()); } else { map.remove(&key); }
    }

    /// The confirmed command of an enabled project, spelling-insensitive; `None` unless enabled.
    pub fn command_for(&self, project: &str) -> Option<String> {
        self.inner.read().unwrap_or_else(|p| p.into_inner()).get(&crate::assistant::norm(project)).cloned()
    }

    pub fn enabled(&self, project: &str) -> bool { self.command_for(project).is_some() }

    pub fn predicate(self: &Arc<Self>) -> super::Enabled {
        let config = Arc::clone(self);
        Arc::new(move |project: &str| config.enabled(project))
    }
}
