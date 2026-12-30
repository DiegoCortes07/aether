//! Persistent FIFO build queue and 2-slot capacity accounting for the VM build node.
//!
//! All queue mutations happen under `serve.lock`; callers never hold that lock while
//! invoking systemd or materializing checkouts.

use super::{
    lower_hex, path_present_or_unavailable, read_json, replace_json_atomic,
    valid_run_id, write_json_atomic,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) const MAX_ACTIVE_BUILDS: usize = aether_run::MAX_CONCURRENT_BUILDS;
pub(crate) const MAX_QUEUE_WAIT_SECS: u64 = 6 * 60 * 60;
pub(crate) const STOP_MARGIN_MS: u64 = 5 * 60 * 1000;
const FILE: &str = "queue.json";
const VERSION: u8 = 1;
const MAX_QUEUED: usize = 64;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QueueEntry {
    pub run: String,
    pub attempt: u32,
    pub epoch: u64,
    pub spec_sha: String,
    pub enqueued_ms: u64,
    pub enqueued_boot_ms: u64,
    pub queue_deadline_ms: u64,
}

impl QueueEntry {
    fn valid(&self) -> bool {
        valid_run_id(&self.run)
            && self.attempt == 1
            && self.epoch > 0
            && lower_hex(&self.spec_sha, 64)
            && self.enqueued_ms > 0
            && self.queue_deadline_ms > self.enqueued_ms
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BuildQueue {
    pub version: u8,
    pub entries: Vec<QueueEntry>,
}

impl BuildQueue {
    pub(crate) fn empty() -> Self {
        Self { version: VERSION, entries: Vec::new() }
    }

    pub(crate) fn load(state_dir: &Path) -> Result<Self, String> {
        let path = state_dir.join(FILE);
        if !path_present_or_unavailable(&path) {
            return Ok(Self::empty());
        }
        let queue: Self = read_json(&path)?;
        queue.validate()?;
        Ok(queue)
    }

    pub(crate) fn save(&self, state_dir: &Path) -> Result<(), String> {
        self.validate()?;
        let path = state_dir.join(FILE);
        if path_present_or_unavailable(&path) {
            replace_json_atomic(state_dir, FILE, self)
        } else {
            write_json_atomic(state_dir, FILE, self)
        }
    }

    pub(crate) fn position(&self, run: &str, attempt: u32) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.run == run && entry.attempt == attempt)
            .map(|index| index + 1)
    }

    pub(crate) fn is_full(&self) -> bool {
        self.entries.len() >= MAX_QUEUED
    }

    pub(crate) fn push(&mut self, entry: QueueEntry) -> Result<usize, String> {
        if !entry.valid() {
            return Err("invalid queue entry".into());
        }
        if let Some(pos) = self.position(&entry.run, entry.attempt) {
            let existing = &self.entries[pos - 1];
            return if existing.epoch == entry.epoch && existing.spec_sha == entry.spec_sha {
                Ok(pos)
            } else {
                Err("queue identity mismatch".into())
            };
        }
        if self.is_full() {
            return Err("build_queue_full".into());
        }
        self.entries.push(entry);
        Ok(self.entries.len())
    }

    pub(crate) fn remove(&mut self, run: &str, attempt: u32) -> Option<QueueEntry> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.run == run && entry.attempt == attempt)?;
        Some(self.entries.remove(index))
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION || self.entries.len() > MAX_QUEUED {
            return Err("invalid build queue".into());
        }
        for (i, entry) in self.entries.iter().enumerate() {
            if !entry.valid() {
                return Err("invalid build queue entry".into());
            }
            if self.entries[..i]
                .iter()
                .any(|prev| prev.run == entry.run && prev.attempt == entry.attempt)
            {
                return Err("duplicate build queue entry".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CapacitySnapshot {
    pub active: usize,
    pub queued: usize,
    pub corrupt: bool,
}

impl CapacitySnapshot {
    pub(crate) fn slots_available(self) -> usize {
        if self.corrupt {
            0
        } else {
            MAX_ACTIVE_BUILDS.saturating_sub(self.active)
        }
    }

    pub(crate) fn busy(self) -> bool {
        self.corrupt || self.active >= MAX_ACTIVE_BUILDS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn entry(fill: &str) -> QueueEntry {
        QueueEntry {
            run: fill.repeat(32),
            attempt: 1,
            epoch: 1,
            spec_sha: "a".repeat(64),
            enqueued_ms: 10_000,
            enqueued_boot_ms: 5_000,
            queue_deadline_ms: 50_000,
        }
    }

    #[test]
    fn fifo_queue_persists_reindexes_on_remove_and_rejects_duplicates() {
        let dir = std::env::temp_dir().join(format!(
            "aether-queue-test-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();

        let mut queue = BuildQueue::load(&dir).unwrap();
        assert!(queue.entries.is_empty());
        assert_eq!(queue.push(entry("1")).unwrap(), 1);
        assert_eq!(queue.push(entry("2")).unwrap(), 2);
        assert_eq!(queue.push(entry("3")).unwrap(), 3);
        // Exact duplicate returns existing position without duplicating.
        assert_eq!(queue.push(entry("2")).unwrap(), 2);
        queue.save(&dir).unwrap();

        let mut reloaded = BuildQueue::load(&dir).unwrap();
        assert_eq!(reloaded.position(&"1".repeat(32), 1), Some(1));
        assert_eq!(reloaded.position(&"2".repeat(32), 1), Some(2));
        assert_eq!(reloaded.position(&"3".repeat(32), 1), Some(3));

        // Removing middle entry preserves FIFO order and shifts 3 -> position 2.
        assert!(reloaded.remove(&"2".repeat(32), 1).is_some());
        reloaded.save(&dir).unwrap();
        let after = BuildQueue::load(&dir).unwrap();
        assert_eq!(after.position(&"1".repeat(32), 1), Some(1));
        assert_eq!(after.position(&"2".repeat(32), 1), None);
        assert_eq!(after.position(&"3".repeat(32), 1), Some(2));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn capacity_snapshot_fails_closed_when_corrupt_and_caps_at_two() {
        assert_eq!(CapacitySnapshot { active: 0, queued: 0, corrupt: false }.slots_available(), 2);
        assert!(!CapacitySnapshot { active: 1, queued: 0, corrupt: false }.busy());
        assert_eq!(CapacitySnapshot { active: 1, queued: 0, corrupt: false }.slots_available(), 1);
        assert!(CapacitySnapshot { active: 2, queued: 0, corrupt: false }.busy());
        assert_eq!(CapacitySnapshot { active: 2, queued: 3, corrupt: false }.slots_available(), 0);
        assert!(CapacitySnapshot { active: 0, queued: 0, corrupt: true }.busy());
        assert_eq!(CapacitySnapshot { active: 0, queued: 0, corrupt: true }.slots_available(), 0);
    }
}
