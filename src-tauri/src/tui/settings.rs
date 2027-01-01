//! The TUI's own settings (terminal-manager S12): one small JSON file, `tui-settings.json`, in the data root the TUI
//! already joins (`root::data_root`, the shared data root; the image pastes live there too). It holds the theme, the
//! names of the hosted terminals (`/alias`, terminal-manager S8) and the planet's ornaments (planet-ornaments):
//! `{"theme": "claro", "aliases": {"a1": "revisor"}, "planet": {"heart": true, "name": true}}`.
//! Reading never fails: a missing, unreadable or corrupt file, or a value of the wrong kind, reads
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
    #[cfg(not(test))]
    return super::root::data_root().ok().map(|root| root.as_path().to_path_buf());
}

thread_local! {
    #[cfg(test)]
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    static READ_BATCH: std::cell::RefCell<Option<Map<String, Value>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` while reusing a single read+parse of `tui-settings.json` for all `saved_*` queries on this thread.
pub(super) fn with_read_batch<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(Option<Map<String, Value>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            READ_BATCH.with_borrow_mut(|slot| *slot = self.0.take());
        }
    }
    let loaded = root().map(|r| read(&r.join(FILE))).unwrap_or_default();
    let prev = READ_BATCH.with_borrow_mut(|slot| slot.replace(loaded));
    let _reset = Reset(prev);
    f()
}

/// Reads from the active startup batch when present, otherwise opens `tui-settings.json` directly.
fn with_settings<T>(f: impl FnOnce(&Map<String, Value>) -> T) -> Option<T> {
    let mut f = Some(f);
    if let Some(result) = READ_BATCH.with_borrow(|slot| slot.as_ref().map(|s| f.take().unwrap()(s))) {
        return Some(result);
    }
    let root = root()?;
    Some(f.take().unwrap()(&read(&root.join(FILE))))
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
    with_settings(|s| s.get(THEME).and_then(Value::as_str).map(str::to_owned)).flatten()
}

/// Saves `name` as the theme, keeping every other key of the file. Fails when there is no data root or the file cannot
/// be written; the old file is then as it was.
pub(super) fn save_theme(name: &str) -> io::Result<()> {
    update(|settings| {
        settings.insert(THEME.to_owned(), Value::String(name.to_owned()));
    })
    .map(drop)
}

/// The key of the interface in use (`tui::interface`, bandeja-riel-orbita S7): `{"interface": "riel"}`.
const INTERFACE: &str = "interface";

/// The saved interface's name, as it was written; `None` when there is no file, no root, no such key, or it is not text.
pub(super) fn saved_interface() -> Option<String> {
    with_settings(|s| s.get(INTERFACE).and_then(Value::as_str).map(str::to_owned)).flatten()
}

/// Saves `name` as the interface (`/interfaz`), keeping every other key of the file. Fails, changing nothing, when there
/// is no data root or the file cannot be written.
pub(super) fn save_interface(name: &str) -> io::Result<()> {
    update(|settings| {
        settings.insert(INTERFACE.to_owned(), Value::String(name.to_owned()));
    })
    .map(drop)
}

/// The optional wide-Riel column preference; the layout module owns its schema and validation.
const COLUMNS: &str = "columns";

/// The saved column preference as raw JSON, left for the layout module to validate.
pub(super) fn saved_columns() -> Option<Value> {
    with_settings(|s| s.get(COLUMNS).cloned()).flatten()
}

/// Saves the optional column preference while retaining every unrelated setting.
pub(super) fn save_columns(value: &Value) -> io::Result<()> {
    update(|settings| {
        settings.insert(COLUMNS.to_owned(), value.clone());
    })
    .map(drop)
}

/// The key of the user's last look at the screen (`tui::away`, bandeja-riel-orbita S15): epoch ms, `{"last_look": 1800000000000}`.
const LAST_LOOK: &str = "last_look";

/// The last look saved; `None` when there is no file, no root, no such key, or it is not a whole number.
pub(super) fn saved_last_look() -> Option<u64> {
    let root = root()?;
    read(&root.join(FILE)).get(LAST_LOOK).and_then(Value::as_u64)
}

/// Saves `ms` as the last look, keeping every other key of the file. Fails, changing nothing, when there is no data
/// root or the file cannot be written.
pub(super) fn save_last_look(ms: u64) -> io::Result<()> {
    update(|settings| {
        settings.insert(LAST_LOOK.to_owned(), Value::from(ms));
    })
    .map(drop)
}

/// The key of the planet's ornaments (planet-ornaments, `universe::Ornaments`): `{"planet": {"heart": true, "name": true}}`.
const PLANET: &str = "planet";

/// Whether the settings turn on each of the planet's ornaments `names` (`"heart"`, `"name"`), in their order, from one
/// read of the file: only `true` does; no file, no root, no such key or any other value leaves it off.
pub(super) fn saved_ornaments<const N: usize>(names: [&str; N]) -> [bool; N] {
    with_settings(|settings| {
        names.map(|name| settings.get(PLANET).and_then(|planet| planet.get(name)).and_then(Value::as_bool).unwrap_or(false))
    }).unwrap_or([false; N])
}

/// Saves the planet's ornament `name` as `on` (`/planet`), keeping the other ornament and every other key of the file;
/// a `planet` that is not an object is replaced by one. Fails, changing nothing, when there is no data root or the
/// file cannot be written.
pub(super) fn save_ornament(name: &str, on: bool) -> io::Result<()> {
    update(|settings| {
        let mut planet = match settings.remove(PLANET) {
            Some(Value::Object(planet)) => planet,
            _ => Map::new(),
        };
        planet.insert(name.to_owned(), Value::Bool(on));
        settings.insert(PLANET.to_owned(), Value::Object(planet));
    })
    .map(drop)
}

/// The key of the list of orders of the chat (`chat::orders`), open or closed: `{"orders_open": true}`.
const ORDERS_OPEN: &str = "orders_open";

/// Whether the user left the list of orders open; closed when there is no file, no root, no such key or another value.
pub(super) fn saved_orders_open() -> bool {
    with_settings(|s| s.get(ORDERS_OPEN).and_then(Value::as_bool)).flatten().unwrap_or_default()
}

/// Saves whether the list of orders is `open`, keeping every other key of the file. Fails, changing nothing, when there
/// is no data root or the file cannot be written.
pub(super) fn save_orders_open(open: bool) -> io::Result<()> {
    update(|settings| {
        settings.insert(ORDERS_OPEN.to_owned(), Value::Bool(open));
    })
    .map(drop)
}

/// The key of the quotas taken off the board (`/cuotas`): `{"hidden_quotas": ["codex", "deepseek"]}`.
const HIDDEN_QUOTAS: &str = "hidden_quotas";

/// The ids of the quotas the settings hide, in their order; none when there is no file, no root, no such key or it is
/// not a list (an entry that is not text, or blank, is left out).
pub(super) fn saved_hidden_quotas() -> Vec<String> {
    with_settings(|settings| {
        let Some(Value::Array(ids)) = settings.get(HIDDEN_QUOTAS) else { return Vec::new() };
        ids.iter().filter_map(Value::as_str).map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned).collect()
    }).unwrap_or_default()
}

/// Saves the hidden quotas (`/cuotas`), keeping every other key of the file; an empty list removes the key. Fails,
/// changing nothing, when there is no data root or the file cannot be written.
pub(super) fn save_hidden_quotas(ids: &[String]) -> io::Result<()> {
    update(|settings| {
        settings.remove(HIDDEN_QUOTAS);
        if !ids.is_empty() {
            settings.insert(HIDDEN_QUOTAS.to_owned(), Value::Array(ids.iter().cloned().map(Value::String).collect()));
        }
    })
    .map(drop)
}

/// The names this computer gives the host's terminals (terminal-manager S8 `/alias`, `r` on the radar), by host id.
pub(crate) type Aliases = std::collections::BTreeMap<String, String>;
/// The key of the names: `{"aliases": {"<host id>": "<name>"}}`.
const ALIASES: &str = "aliases";
/// The longest a name is kept.
pub(crate) const ALIAS_CHARS: usize = 40;

/// A name as it is kept: one line (control characters are blanks), its blanks collapsed, at most `ALIAS_CHARS`.
pub(crate) fn alias_text(name: &str) -> String {
    let flat: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ALIAS_CHARS).collect()
}

fn aliases_of(settings: &Map<String, Value>) -> Aliases {
    let Some(Value::Object(names)) = settings.get(ALIASES) else { return Aliases::new() };
    names.iter().filter_map(|(id, name)| Some((id.clone(), alias_text(name.as_str()?))).filter(|(_, name)| !name.is_empty())).collect()
}

/// The saved names; none when there is no file, no root, no such key, or it is not an object (a name that is not
/// text, or blank, is left out).
pub(super) fn saved_aliases() -> Aliases {
    with_settings(aliases_of).unwrap_or_default()
}

/// Gives terminal `id` the name `name` (kept as `alias_text` says), or takes its name away when `name` is `None` or
/// blank, keeping every other key and every other name of the file. Returns the names now saved. Fails, changing
/// nothing, when there is no data root or the file cannot be written.
pub(super) fn save_alias(id: &str, name: Option<&str>) -> io::Result<Aliases> {
    let name = name.map(alias_text).filter(|name| !name.is_empty());
    let settings = update(|settings| {
        let mut names = match settings.remove(ALIASES) {
            Some(Value::Object(names)) => names,
            _ => Map::new(),
        };
        match &name {
            Some(name) => drop(names.insert(id.to_owned(), Value::String(name.clone()))),
            None => drop(names.remove(id)),
        }
        if !names.is_empty() {
            settings.insert(ALIASES.to_owned(), Value::Object(names));
        }
    })?;
    Ok(aliases_of(&settings))
}

/// Reads the file, applies `change` and writes it back whole: a temporary file next to it, renamed over it, so a crash
/// in the middle leaves the old file. Returns what was written.
fn update(change: impl FnOnce(&mut Map<String, Value>)) -> io::Result<Map<String, Value>> {
    let root = root().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "sin carpeta de datos"))?;
    let path = root.join(FILE);
    let mut settings = read(&path);
    change(&mut settings);
    let text = serde_json::to_string_pretty(&Value::Object(settings.clone())).map_err(io::Error::other)?;
    std::fs::create_dir_all(&root)?;
    let temporary = root.join(format!("{FILE}.tmp"));
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, &path)?;
    READ_BATCH.with_borrow_mut(|slot| {
        if slot.is_some() {
            *slot = Some(settings.clone());
        }
    });
    Ok(settings)
}
