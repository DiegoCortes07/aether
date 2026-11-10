//! Explicit storage input; resolution belongs to the host, not the observer.

use std::path::{Path, PathBuf};

/// An absolute path, not a permission guard or canonical singleton identity.
/// Preserves spelling (including `..` and non-Unicode) without filesystem IO.
#[derive(Debug)]
pub(crate) struct DataRoot(PathBuf);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RelativeDataRoot;

impl std::fmt::Display for RelativeDataRoot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("data root must be absolute")
    }
}

impl std::error::Error for RelativeDataRoot {}

impl DataRoot {
    pub(crate) fn new(path: PathBuf) -> Result<Self, RelativeDataRoot> {
        if !path.is_absolute() {
            return Err(RelativeDataRoot);
        }
        Ok(Self(path))
    }

    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn memory_path(&self) -> PathBuf {
        self.0.join(crate::persistence::DB_FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::DataRoot;
    use crate::persistence::DB_FILE;
    use std::path::PathBuf;

    fn synthetic_root() -> PathBuf {
        // Derive only from the project, never a user data directory.
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("absent-data-root-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn exact_legacy_join_without_creating_or_mutating_root() {
        let absent = synthetic_root();
        assert!(!absent.exists());
        for suffix in ["", "space dir", "space dir/../mémoire"] {
            let input = if suffix.is_empty() { absent.clone() } else { absent.join(suffix) };
            let original = input.clone();
            let root = DataRoot::new(input).unwrap();
            assert_eq!(root.memory_path().as_os_str(), original.join(DB_FILE).as_os_str());
            assert!(!absent.exists());
        }
    }

    #[test]
    fn empty_and_relative_roots_are_rejected_without_creating_directories() {
        let relative = PathBuf::from(format!("absent-relative-{}", uuid::Uuid::new_v4()));
        assert!(!relative.exists());
        for input in [PathBuf::new(), PathBuf::from("."), PathBuf::from("../data"), relative.clone()] {
            assert_eq!(DataRoot::new(input).unwrap_err().to_string(), "data root must be absolute");
        }
        assert!(!relative.exists());
    }

    #[cfg(windows)]
    #[test]
    fn windows_requires_drive_or_unc_and_root() {
        for input in [r"C:data", r"C:", r"\data", "/data"] {
            assert!(DataRoot::new(PathBuf::from(input)).is_err(), "{input}");
        }
        for input in [r"C:\synthetic data\..\mémoire", r"\\synthetic-host\share\data"] {
            let input = PathBuf::from(input);
            assert_eq!(DataRoot::new(input.clone()).unwrap().memory_path().as_os_str(), input.join(DB_FILE).as_os_str());
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_root_spelling_is_preserved() {
        use std::os::unix::ffi::OsStringExt;
        let input = synthetic_root().join(std::ffi::OsString::from_vec(vec![b'd', 0xff]));
        assert_eq!(DataRoot::new(input.clone()).unwrap().memory_path().as_os_str(), input.join(DB_FILE).as_os_str());
    }

    #[cfg(windows)]
    #[test]
    fn non_unicode_root_spelling_is_preserved() {
        use std::os::windows::ffi::OsStringExt;
        let input = synthetic_root().join(std::ffi::OsString::from_wide(&[b'd' as u16, 0xd800]));
        assert_eq!(DataRoot::new(input.clone()).unwrap().memory_path().as_os_str(), input.join(DB_FILE).as_os_str());
    }
}
