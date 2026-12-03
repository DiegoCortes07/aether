//! A scratch home for the tests of the guards that keep Aether's own folders out of reach (`is_aether_data_path`).
use std::ffi::OsString;
use std::path::PathBuf;

/// How the environment looks: only `HOME`, or `HOME` plus the three XDG variables pointing elsewhere.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mode {
    Plain,
    Xdg,
}

pub(crate) struct Fixture {
    /// Real (canonical) scratch folder; everything below it exists.
    pub(crate) base: PathBuf,
    pub(crate) home: PathBuf,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let base = std::env::temp_dir().join(format!("aether-data-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let home = base.join("home");
        for folder in [
            "home/.local/share/aether", "home/.local/state/aether", "home/.local/share/aether-notes", "home/.local/share/other",
            "home/projects/app", "xdg-data/aether", "xdg-data/aether-notes", "xdg-state/aether", "xdg-state/other", "xdg-run/aether",
        ] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        for file in [
            "home/.local/share/aether/aether.db", "home/.local/state/aether/host.json", "home/.local/share/aether-notes/notes.txt",
            "home/.local/share/other/notes.txt", "home/projects/app/lib.rs", "xdg-data/aether/aether.db", "xdg-state/aether/host.json",
            "xdg-run/aether/observer.sock", "xdg-data/aether-notes/notes.txt", "xdg-state/other/notes.txt",
        ] {
            std::fs::write(base.join(file), "contenido\n").unwrap();
        }
        Self { base, home }
    }

    /// The injected environment of `mode`.
    pub(crate) fn env(&self, mode: Mode) -> impl Fn(&str) -> Option<OsString> + 'static {
        let (home, base) = (self.home.clone(), self.base.clone());
        move |name| match (name, mode) {
            ("HOME", _) => Some(home.clone().into_os_string()),
            ("XDG_DATA_HOME", Mode::Xdg) => Some(base.join("xdg-data").into_os_string()),
            ("XDG_STATE_HOME", Mode::Xdg) => Some(base.join("xdg-state").into_os_string()),
            ("XDG_RUNTIME_DIR", Mode::Xdg) => Some(base.join("xdg-run").into_os_string()),
            _ => None,
        }
    }

    /// Aether's own folders in `mode`: each is refused as itself and for anything under it.
    pub(crate) fn protected(&self, mode: Mode) -> Vec<PathBuf> {
        let mut folders = vec![self.home.join(".local/share/aether"), self.home.join(".local/state/aether")];
        if matches!(mode, Mode::Xdg) {
            folders.extend(["xdg-data/aether", "xdg-state/aether", "xdg-run/aether"].map(|folder| self.base.join(folder)));
        }
        folders
    }

    /// Folders that only look like them: whole-component siblings and an ordinary project.
    pub(crate) fn allowed(&self, mode: Mode) -> Vec<PathBuf> {
        let mut folders = vec![self.home.join(".local/share/aether-notes"), self.home.join(".local/share/other"), self.home.join("projects/app")];
        if matches!(mode, Mode::Xdg) {
            folders.extend(["xdg-data/aether-notes", "xdg-state/other"].map(|folder| self.base.join(folder)));
        }
        folders
    }

    /// The same folders in the two environments, for a guard to try each way.
    pub(crate) fn modes() -> [Mode; 2] {
        [Mode::Plain, Mode::Xdg]
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}
