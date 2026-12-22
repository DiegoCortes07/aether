//! The deferred integrations that still wait, kept so that closing AETHER does not forget them. A row lasts as long as
//! the wait: it goes when its batch starts, is asked for, is blocked or is cancelled. One window attends it, which is
//! told by a lock (`aether::deferred_integrate::kept`), and whoever deletes it is the one that acts on it, so two
//! windows never integrate the same batch.
use super::Memory;
use rusqlite::{params, OptionalExtension};
use std::path::{Path, PathBuf};

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS aether_deferred_integrations (
  id TEXT PRIMARY KEY,
  created_ms INTEGER NOT NULL,
  batch TEXT NOT NULL
);
";

impl Memory {
    /// Keeps a waiting integration, in place of the one kept with its id.
    pub(crate) fn deferred_add(&self, id: &str, created_ms: u64, batch: &str) -> Result<(), String> {
        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO aether_deferred_integrations (id, created_ms, batch) VALUES (?1,?2,?3)",
            params![id, created_ms as i64, batch],
        ).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Keeps what changed of a waiting integration; one that is not kept any more stays forgotten.
    pub(crate) fn deferred_update(&self, id: &str, batch: &str) -> Result<(), String> {
        self.conn.lock().unwrap().execute("UPDATE aether_deferred_integrations SET batch = ?2 WHERE id = ?1", params![id, batch])
            .map(|_| ()).map_err(|e| e.to_string())
    }

    /// Forgets a waiting integration. Whether it was still kept: when it was not, somebody else took it.
    pub(crate) fn deferred_take(&self, id: &str) -> Result<bool, String> {
        self.conn.lock().unwrap().execute("DELETE FROM aether_deferred_integrations WHERE id = ?1", [id])
            .map(|gone| gone > 0).map_err(|e| e.to_string())
    }

    /// The kept integrations, oldest first: the id of each one and what it is.
    pub(crate) fn deferred_all(&self) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, batch FROM aether_deferred_integrations ORDER BY created_ms, id").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// The kept integration `id`; `None` when it is not kept any more or cannot be read.
    pub(crate) fn deferred_one(&self, id: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT batch FROM aether_deferred_integrations WHERE id = ?1", [id], |r| r.get(0)).optional().ok()?
    }

    /// The folder this database is in; `None` for one that is only in memory.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        let conn = self.conn.lock().unwrap();
        let file = conn.path().filter(|file| !file.is_empty())?;
        Path::new(file).parent().map(Path::to_path_buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_still_there_when_the_file_is_opened_again_until_somebody_takes_it() {
        let dir = std::env::temp_dir().join(format!("aether-deferred-{}", uuid::Uuid::new_v4()));
        let open = || Memory::open(&dir.join("m.db")).unwrap();
        let first = open();
        first.deferred_add("int-b", 2, "b").unwrap();
        first.deferred_add("int-a", 1, "a").unwrap();
        first.deferred_update("int-a", "a2").unwrap();
        first.deferred_update("int-c", "never kept").unwrap();
        let second = open();
        let row = |id: &str, batch: &str| (id.to_owned(), batch.to_owned());
        assert_eq!(second.deferred_all(), Ok(vec![row("int-a", "a2"), row("int-b", "b")]), "oldest first");
        assert_eq!((second.deferred_one("int-a").as_deref(), second.deferred_one("int-c")), (Some("a2"), None));
        assert_eq!((second.deferred_take("int-a"), first.deferred_take("int-a")), (Ok(true), Ok(false)), "one of the two");
        assert_eq!(first.deferred_all(), Ok(vec![row("int-b", "b")]));
        assert_eq!((first.folder(), Memory::open_in_memory().unwrap().folder()), (Some(dir.clone()), None));
        drop((first, second));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
