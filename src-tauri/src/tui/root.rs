//! Data root of the terminal client: on Windows the Roaming AppData folder joined with `IDENTIFIER`; on Linux
//! `$XDG_DATA_HOME/aether` (`~/.local/share/aether`). `platform_paths` spells both.
//!
//! The Windows contract: `SHGetKnownFolderPath(FOLDERID_RoamingAppData, 0, null)` joined with `IDENTIFIER` and nothing
//! else: no canonicalization, case folding or trailing separator. The observer's label is a hash of the exact spelling,
//! so a different spelling would silently point the terminal at another observer.
//!
//! `IDENTIFIER` names the folder every existing install already uses (the removed desktop app created it; the
//! observer, the TUI and their database still live in it), so it is a data contract pinned by `tui/root/tests.rs`.
//! Nothing under the folder is read, created or opened here.
use crate::observer::data_root::DataRoot;
use std::io;
#[cfg(test)]
use std::path::PathBuf;

/// The folder name under Roaming AppData (a data contract, pinned by a test).
#[cfg(test)]
pub(super) const IDENTIFIER: &str = crate::platform_paths::WINDOWS_DATA_IDENTIFIER;

/// Fixed failure text; no OS detail.
pub(super) const UNRESOLVED: &str = "no se pudo resolver la carpeta de datos del observador";

#[cfg(all(test, windows))]
pub(super) use crate::platform_paths::windows::roaming_app_data;

/// The base joined with `IDENTIFIER`, nothing more.
#[cfg(test)]
pub(super) fn with_identifier(base: PathBuf) -> PathBuf {
    base.join(IDENTIFIER)
}

/// The data root for this user. Errors carry only the fixed `UNRESOLVED` text.
pub(super) fn data_root() -> io::Result<DataRoot> {
    let root = crate::platform_paths::data_root().ok_or_else(|| io::Error::other(UNRESOLVED))?;
    DataRoot::new(root).map_err(|_| io::Error::other(UNRESOLVED))
}

#[cfg(test)]
mod tests;
