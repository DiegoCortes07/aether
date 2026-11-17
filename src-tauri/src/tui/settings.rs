//! The TUI's own settings (terminal-manager S12): one small JSON file, `tui-settings.json`, in the data root the TUI
//! already joins (`root::data_root`, the desktop's folder; the image pastes live there too). It holds the theme for now:
//! `{"theme": "claro"}`. Reading never fails: a missing, unreadable or corrupt file, or a value of the wrong kind, reads
//! as no setting, and the caller keeps its default. Saving keeps every other key the file holds, creates the folder when
//! it is missing, and writes a temporary file next to the real one that is then renamed over it, so a crash in the
//! middle leaves the old file whole.
//!
//! The tests never touch the real folder: under `cfg(test)` the root is only the one a test thread set (`set_root`),
//! and without one nothing is read or written.
use serde_json::{Map, Value};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The file, in the data root.
pub(super) const FILE: &str = "tui-settings.json";
/// The key of the theme's name.
const THEME: &str = "theme";

/// The folder the file lives in: the data root, when there is one.
fn root() -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_ROOT.with(|root| root.borrow().clone());
    #[cfg(all(windows, not(test)))]
    return super::root::data_root().ok().map(|root| root.as_path().to_path_buf());
    #[cfg(all(not(windows), not(test)))]
    return None;
}

#[cfg(test)]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The root this test thread reads and writes its settings under; `None` is no root at all.
#[cfg(test)]
pub(super) fn set_root(root: Option<PathBuf>) {
    TEST_ROOT.with(|cell| *cell.borrow_mut() = root);
}

/// The settings as a JSON object; anything else (no file, unreadable, corrupt, not an object) is an empty one.
fn read(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| match value {
        Value::Object(map) => Some(map),
        _ => None,
    }).unwrap_or_default()
}

/// The saved theme's name, as it was written; `None` when there is no file, no root, no such key, or it is not text.
pub(super) fn saved_theme() -> Option<String> {
    let root = root()?;
    read(&root.join(FILE)).get(THEME).and_then(Value::as_str).map(str::to_owned)
}

/// Saves `name` as the theme, keeping every other key of the file. Fails when there is no data root or the file cannot
/// be written; the old file is then as it was.
pub(super) fn save_theme(name: &str) -> io::Result<()> {
    let root = root().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "sin carpeta de datos"))?;
    let path = root.join(FILE);
    let mut settings = read(&path);
    settings.insert(THEME.to_owned(), Value::String(name.to_owned()));
    let text = serde_json::to_string_pretty(&Value::Object(settings)).map_err(io::Error::other)?;
    std::fs::create_dir_all(&root)?;
    let temporary = root.join(format!("{FILE}.tmp"));
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, &path)
}
