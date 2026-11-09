//! Data root of the terminal client: the folder the desktop already uses, resolved without Tauri.
//!
//! Why this is byte-identical to the desktop's `app.path().app_data_dir()`: in Tauri 2.12.5 that is
//! `dirs::data_dir().join(config.identifier)` (cargo registry `tauri-2.12.5/src/path/desktop.rs:251-256`;
//! the `appDirectoriesOverride` config, which would replace it, is absent), and on Windows
//! `dirs::data_dir()` is `SHGetKnownFolderPath(FOLDERID_RoamingAppData, 0, null)` with the returned
//! buffer freed by `CoTaskMemFree` (`dirs-6.0.0/src/win.rs`, `dirs-sys-0.5.0::known_folder`). This
//! module makes exactly that call and the same `join`, with no canonicalization, case folding or
//! trailing separator: the pipe label is a hash of the exact spelling, so a different spelling would
//! silently point the terminal at another observer.
//!
//! The identifier is a constant here because the library cannot read `tauri.conf.json` at run time;
//! tests pin it to the file (and pin that nothing overrides the directories) instead of trusting a
//! hand-copied string. Nothing under the folder is read, created or opened here.
use crate::observer::data_root::DataRoot;
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

/// `identifier` of `tauri.conf.json` (pinned by a test).
pub(super) const IDENTIFIER: &str = "dev.diegocortes.agentradar";

/// Fixed failure text; no OS detail.
pub(super) const UNRESOLVED: &str = "no se pudo resolver la carpeta de datos del observador";

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `FOLDERID_RoamingAppData` {3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}.
const FOLDERID_ROAMING_APP_DATA: Guid = Guid {
    data1: 0x3EB6_85DB,
    data2: 0x65F9,
    data3: 0x4CF6,
    data4: [0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D],
};

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(folder: *const Guid, flags: u32, token: *mut c_void, path: *mut *mut u16) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(memory: *mut c_void);
}

/// Owns the `CoTaskMem` buffer `SHGetKnownFolderPath` returns, even when it fails (the docs require freeing it either way).
struct Buffer(*mut u16);
impl Drop for Buffer {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { CoTaskMemFree(self.0.cast()) } }
    }
}

/// The Roaming AppData folder, or `None` when the shell cannot answer. Does not touch the folder.
pub(super) fn roaming_app_data() -> Option<PathBuf> {
    let mut raw: *mut u16 = std::ptr::null_mut();
    // KF_FLAG_DEFAULT (0) and no token: the current user, exactly like `dirs`.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_ROAMING_APP_DATA, 0, std::ptr::null_mut(), &mut raw) };
    let buffer = Buffer(raw);
    if result != 0 || buffer.0.is_null() { return None; }
    let mut len = 0;
    // NUL-terminated UTF-16 owned by the shell; read only up to the terminator.
    while unsafe { *buffer.0.add(len) } != 0 { len += 1; }
    let wide = unsafe { std::slice::from_raw_parts(buffer.0, len) };
    Some(PathBuf::from(std::ffi::OsString::from_wide(wide)))
}

/// Tauri's join, nothing more.
pub(super) fn with_identifier(base: PathBuf) -> PathBuf {
    base.join(IDENTIFIER)
}

/// The desktop's data root for this user. Errors carry only the fixed `UNRESOLVED` text.
pub(super) fn data_root() -> io::Result<DataRoot> {
    let base = roaming_app_data().ok_or_else(|| io::Error::other(UNRESOLVED))?;
    DataRoot::new(with_identifier(base)).map_err(|_| io::Error::other(UNRESOLVED))
}

#[cfg(test)]
mod tests;
