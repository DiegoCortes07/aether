//! One compare-and-swap record per primary checkout. Reading never restarts a remote action.
use super::Memory;
use crate::aether::{cloud::{LocalPolicy, Project}, workspace};
use rusqlite::params;
use std::path::Path;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS cloud_projects (
    root TEXT PRIMARY KEY,
    version INTEGER NOT NULL,
    git_only INTEGER NOT NULL,
    state TEXT NOT NULL
);";

fn key(path: &Path) -> String {
    crate::assistant::norm(&path.to_string_lossy())
}

fn unavailable<T>(_: T) -> String { "Cannot read or persist the Cloud Integration record.".into() }

impl Memory {
    pub(crate) fn cloud_projects(&self) -> Result<Vec<Project>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let mut stmt = conn.prepare("SELECT root, version, state, git_only FROM cloud_projects ORDER BY root").map_err(unavailable)?;
        let rows = stmt.query_map([], |row| Ok((
            row.get::<_, String>(0)?, row.get::<_, u64>(1)?, row.get::<_, String>(2)?, row.get::<_, bool>(3)?
        ))).map_err(unavailable)?;
        rows.map(|row| {
            let (root, version, state, guarded) = row.map_err(unavailable)?;
            let p: Project = serde_json::from_str(&state).map_err(unavailable)?;
            p.validate_record()?;
            if p.version != version || key(&p.root) != root
                || guarded != (p.enabled && p.profile.local_policy == LocalPolicy::GitOnly)
            {
                return Err(unavailable(()));
            }
            Ok(p)
        }).collect()
    }

    /// No SQLite locks are held over Git, filesystem or network operations.
    pub(crate) fn cloud_store(&self, p: &mut Project) -> Result<(), String> {
        p.validate_record()?;
        let mut next = p.clone();
        next.version = p.version.checked_add(1).ok_or_else(|| unavailable(()))?;
        let state = serde_json::to_string(&next).map_err(unavailable)?;
        let guarded = next.enabled && next.profile.local_policy == LocalPolicy::GitOnly;
        let conn = self.conn.lock().map_err(unavailable)?;
        let sql = if p.version == 0 {
            "INSERT OR IGNORE INTO cloud_projects(root, version, git_only, state) VALUES (?1,?2,?3,?4)"
        } else {
            "UPDATE cloud_projects SET version=?2, git_only=?3, state=?4 WHERE root=?1 AND version=?2 - 1"
        };
        if conn.execute(sql, params![key(&next.root), next.version, guarded, state]).map_err(unavailable)? != 1 {
            return Err("This project changed in another operation. Refresh before confirming again.".into());
        }
        *p = next;
        Ok(())
    }

    pub(crate) fn cloud_git_only(&self, folder: &Path) -> bool {
        let guarded = || -> rusqlite::Result<bool> {
            let any = "SELECT EXISTS(SELECT 1 FROM cloud_projects WHERE git_only=1)";
            if !self.conn.lock().unwrap().query_row::<bool, _, _>(any, [], |r| r.get(0))? {
                return Ok(false);
            }
            let root = workspace::linked_worktree(folder).map(|w| w.parent)
                .or_else(|| workspace::real_path(folder).ok()).unwrap_or_else(|| folder.to_owned());
            for parent in root.ancestors() {
                let sql = "SELECT EXISTS(SELECT 1 FROM cloud_projects WHERE git_only=1 AND root=?1)";
                if self.conn.lock().unwrap().query_row::<bool, _, _>(sql, [key(parent)], |r| r.get(0))? { return Ok(true); }
                if parent.join(".git").exists() { break; }
            }
            Ok(false)
        };
        guarded().unwrap_or(true)
    }

    #[cfg(test)]
    pub(crate) fn cloud_enable_for_test(&self, folder: &Path) {
        // Tests opting into Git-only must not depend on the operator's current pilot policy.
        let mut profile: crate::aether::cloud::Profile = serde_json::from_str(include_str!("../../../.aether/cloud.json")).unwrap();
        profile.local_policy = LocalPolicy::GitOnly;
        let root = workspace::real_path(folder).unwrap_or_else(|_| folder.to_owned());
        self.cloud_store(&mut Project::new(root, profile)).unwrap();
    }
}
