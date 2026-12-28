//! Private and immutable Compute data files shared by downloads and local inspection.
use crate::aether::{edit::handoff::has_single_link, project_state::adapter::file_identity};
use std::{fs::{self, File, OpenOptions}, io::Read, path::Path};

#[cfg(test)]
mod tests;

pub(super) const UNSAFE: &str = "la carpeta de resultados no es segura o no se puede escribir";

pub(super) fn publish(path:&Path, write:impl FnOnce(&mut File) -> Result<(),String>) -> Result<(),String> {
    let temp = path.with_file_name(format!(".{}.new",uuid::Uuid::new_v4().simple()));
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; opts.mode(0o600); }
    let mut out = opts.write(true).create_new(true).open(&temp).map_err(|_| UNSAFE)?;
    // Keep the created object pinned across the user-supplied write and the
    // no-replace link. A substituted staging name is not ours to clean up.
    let identity = file_identity(&out).ok_or(UNSAFE)?;
    let result = write(&mut out).and_then(|_| out.sync_all().map_err(|_| UNSAFE.to_owned()));
    if !same_file(&temp, &out) || file_identity(&out) != Some(identity) {
        return Err(UNSAFE.into());
    }
    if let Err(error) = result.and_then(|_| fs::hard_link(&temp, path).map_err(|_| UNSAFE.to_owned())) {
        if same_file(&temp, &out) { let _ = fs::remove_file(&temp); }
        return Err(error);
    }

    // There are intentionally two names for a moment. Use the no-follow
    // descriptor check here, then require a single link again after cleanup.
    let points_to_writer = |name: &Path| options().open(name)
        .is_ok_and(|file| file_identity(&file) == Some(identity));
    if !points_to_writer(&temp) || !points_to_writer(path) { return Err(UNSAFE.into()); }
    fs::remove_file(&temp).map_err(|_| UNSAFE)?;
    drop(out);
    let published = open_read_private(path)?;
    if file_identity(&published) != Some(identity) { return Err(UNSAFE.into()); }
    Ok(())
}

pub(super) fn safe_dir(dir:&Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && regular(&m))
}

pub(super) fn regular(m:&fs::Metadata) -> bool {
    if m.file_type().is_symlink() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.uid() == unsafe {libc::geteuid()} && (m.is_dir() || m.nlink()==1)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 == 0
    }
    #[cfg(not(any(unix,windows)))]
    { false }
}

pub(super) fn length(path:&Path) -> Result<Option<u64>,String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && regular(&meta) => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(UNSAFE.into()),
    }
}

fn options() -> OpenOptions {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000); // Open the reparse point itself rather than its target.
    }
    opts
}

pub(super) fn open_read_private(path:&Path) -> Result<File,String> {
    let original = fs::symlink_metadata(path).map_err(|_| UNSAFE)?;
    if !original.is_file() || !regular(&original) { return Err(UNSAFE.into()); }
    let file = options().open(path).map_err(|_| UNSAFE)?;
    let actual = file.metadata().map_err(|_| UNSAFE)?;
    if !actual.is_file() || !regular(&actual) || actual.len() != original.len()
        || !has_single_link(&file, &actual).unwrap_or(false) { return Err(UNSAFE.into()); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if actual.dev() != original.dev() || actual.ino() != original.ino() { return Err(UNSAFE.into()); }
    }
    Ok(file)
}

pub(super) fn same_file(path: &Path, file: &File) -> bool {
    let Some(expected) = file_identity(file) else { return false; };
    open_read_private(path).is_ok_and(|current| file_identity(&current) == Some(expected))
}

pub(super) fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = open_read_private(path)?;
    let len = file.metadata().map_err(|_| UNSAFE)?.len();
    if len > limit { return Err(UNSAFE.into()); }
    let mut bytes = Vec::new();
    (&file).take(len.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| UNSAFE)?;
    if bytes.len() as u64 != len || !same_file(path, &file) { return Err(UNSAFE.into()); }
    Ok(bytes)
}

/// A held exclusion lock. An advisory lock belongs to the open file description, which a forked child shares until it
/// execs: unlocking explicitly releases it at once, whatever copies exist (as `observer::ownership::Guard` does).
#[derive(Debug)]
pub(super) struct Lock(File);

impl Lock {
    pub(super) fn hold(file: File) -> Option<Self> {
        file.try_lock().ok()?;
        Some(Self(file))
    }
}

impl Drop for Lock {
    fn drop(&mut self) { let _ = self.0.unlock(); }
}

/// An inter-process exclusion lock, not a persisted "busy" bit. Never truncate.
pub(super) fn lock(path: &Path) -> Result<Lock, String> {
    let file = options().write(true).create(true).truncate(false).open(path).map_err(|_| UNSAFE)?;
    if !same_file(path, &file) { return Err(UNSAFE.into()); }
    Lock::hold(file).ok_or_else(|| "otra ventana está recogiendo esta ejecución".to_owned())
}
