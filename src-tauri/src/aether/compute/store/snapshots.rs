use super::*;

pub(in crate::aether::compute) fn private_dir(path: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(e) = builder.create(path) {
        if e.kind() != std::io::ErrorKind::AlreadyExists { return Err(error(e)); }
    }
    let meta = fs::symlink_metadata(path).map_err(error)?;
    if !meta.is_dir() || !super::super::private::regular(&meta) { return Err(INVALID.into()); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 { return Err("la carpeta de Compute debe ser privada (0700)".into()); }
    }
    Ok(())
}

impl Store {
    /// Called on demand only. A snapshot must never exercise dispatch or clone host authority.
    pub fn snapshot(&self, now: u64) -> Result<(), String> {
        self.writable()?;
        let dir = self.dir.join("snapshots");
        private_dir(&dir)?;
        let day = now / DAY_MS;
        let dest = dir.join(format!("runs-{day}.db"));
        if fs::symlink_metadata(&dest).is_ok_and(|m| m.is_file()) { return Ok(()); }
        let temporary = dir.join(format!(".{}-incomplete", uuid::Uuid::new_v4().simple()));
        let filename = temporary.to_str().ok_or("ruta de copia no representable")?;
        let copied = (|| -> Result<(), String> {
            self.conn.execute("VACUUM INTO ?1", [filename]).map_err(error)?;
            let copy = Connection::open_with_flags(&temporary, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(error)?;
            let result: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0)).map_err(error)?;
            if result != "ok" { return Err("la copia de runs.db no pasó la comprobación de integridad".into()); }
            drop(copy);
            // Publish without replacing a valid snapshot won by another window.
            match fs::hard_link(&temporary, &dest) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dest.is_file() => Ok(()),
                Err(e) => Err(error(e)),
            }
        })();
        let _ = fs::remove_file(&temporary);
        copied?;
        let mut days: Vec<u64> = fs::read_dir(&dir).map_err(error)?.flatten().filter_map(|entry| {
            let name = entry.file_name();
            let n = name.to_str()?.strip_prefix("runs-")?.strip_suffix(".db")?.parse::<u64>().ok()?;
            (n <= day && entry.file_type().ok()?.is_file()).then_some(n)
        }).collect();
        days.sort_unstable();
        days.dedup();
        for old in days.iter().rev().skip(7) {
            if let Err(e) = fs::remove_file(dir.join(format!("runs-{old}.db"))) {
                if e.kind() != std::io::ErrorKind::NotFound { return Err(error(e)); }
            }
        }
        Ok(())
    }
}
