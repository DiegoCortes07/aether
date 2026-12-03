use super::*;
use std::path::Path;

/// A lookup over fixed pairs; every other variable is unset.
fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
    move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| OsString::from(value))
}

fn path(parts: &[&str]) -> PathBuf {
    parts.iter().collect()
}

#[test]
fn the_unix_data_root_is_xdg_data_home_and_falls_back_to_the_home_folder() {
    let set = env(&[("XDG_DATA_HOME", "/data"), ("HOME", "/home/u")]);
    assert_eq!(unix_data_root(&set), Some(path(&["/data", "aether"])));
    let home_only = env(&[("HOME", "/home/u")]);
    assert_eq!(unix_data_root(&home_only), Some(path(&["/home/u", ".local", "share", "aether"])));
}

#[test]
fn the_unix_state_dir_is_xdg_state_home_and_falls_back_to_the_home_folder() {
    let set = env(&[("XDG_STATE_HOME", "/state"), ("HOME", "/home/u")]);
    assert_eq!(unix_state_dir(&set), Some(path(&["/state", "aether"])));
    let home_only = env(&[("HOME", "/home/u")]);
    assert_eq!(unix_state_dir(&home_only), Some(path(&["/home/u", ".local", "state", "aether"])));
}

#[test]
fn the_unix_runtime_dir_is_xdg_runtime_dir_and_falls_back_to_the_state_dir_when_missing_or_empty() {
    let set = env(&[("XDG_RUNTIME_DIR", "/run/user/1000"), ("HOME", "/home/u")]);
    assert_eq!(unix_runtime_dir(&set), Some(path(&["/run/user/1000", "aether"])));
    let missing = env(&[("HOME", "/home/u")]);
    assert_eq!(unix_runtime_dir(&missing), unix_state_dir(&missing));
    let empty = env(&[("XDG_RUNTIME_DIR", ""), ("XDG_STATE_HOME", "/state")]);
    assert_eq!(unix_runtime_dir(&empty), Some(path(&["/state", "aether"])));
}

#[test]
fn an_empty_or_relative_variable_counts_as_missing() {
    let empty = env(&[("XDG_DATA_HOME", ""), ("XDG_STATE_HOME", ""), ("HOME", "/home/u")]);
    assert_eq!(unix_data_root(&empty), Some(path(&["/home/u", ".local", "share", "aether"])));
    assert_eq!(unix_state_dir(&empty), Some(path(&["/home/u", ".local", "state", "aether"])));
    let relative = env(&[("XDG_DATA_HOME", "data"), ("XDG_RUNTIME_DIR", "run"), ("HOME", "/home/u")]);
    assert_eq!(unix_data_root(&relative), Some(path(&["/home/u", ".local", "share", "aether"])));
    assert_eq!(unix_runtime_dir(&relative), Some(path(&["/home/u", ".local", "state", "aether"])));
}

#[test]
fn no_usable_variable_gives_no_folder() {
    for pairs in [&[][..], &[("HOME", "")][..], &[("HOME", "relative/home")][..]] {
        let none = env(pairs);
        assert_eq!(unix_data_root(&none), None, "{pairs:?}");
        assert_eq!(unix_state_dir(&none), None, "{pairs:?}");
        assert_eq!(unix_runtime_dir(&none), None, "{pairs:?}");
    }
}

#[test]
fn the_windows_state_dir_needs_an_absolute_local_app_data() {
    assert_eq!(windows_state_dir(None), None);
    assert_eq!(windows_state_dir(Some(OsString::new())), None);
    assert_eq!(windows_state_dir(Some(OsString::from("relative/dir"))), None);
    let absolute = std::env::temp_dir();
    assert_eq!(windows_state_dir(Some(absolute.clone().into_os_string())), Some(absolute.join("agent-radar")));
}

#[test]
fn the_folder_names_are_the_ones_installs_already_use() {
    // Data contracts: changing one would silently start every user on empty folders.
    assert_eq!(WINDOWS_DATA_IDENTIFIER, "dev.diegocortes.agentradar");
    assert_eq!(WINDOWS_STATE_NAME, "agent-radar");
    assert_eq!(UNIX_NAME, "aether");
}

#[test]
fn a_native_executable_has_the_exe_suffix_only_on_windows() {
    assert_eq!(exe("opencode"), if cfg!(windows) { "opencode.exe" } else { "opencode" });
}

#[test]
fn the_folders_of_this_process_are_absolute_and_end_with_the_platform_name() {
    let (data, state) = if cfg!(windows) { (WINDOWS_DATA_IDENTIFIER, WINDOWS_STATE_NAME) } else { (UNIX_NAME, UNIX_NAME) };
    for (folder, name) in [(data_root(), data), (local_state_dir(), state)] {
        let Some(folder) = folder else { continue };
        assert!(folder.is_absolute(), "{folder:?}");
        assert_eq!(folder.file_name(), Some(Path::new(name).as_os_str()), "{folder:?}");
    }
    assert!(local_state_dir_or_temp().is_absolute());
    assert!(runtime_dir().is_none_or(|dir| dir.is_absolute()));
}

#[test]
fn the_unix_system_directories_are_these_twelve_and_nothing_else() {
    assert_eq!(UNIX_SYSTEM_DIRS, ["etc", "usr", "bin", "sbin", "lib", "lib64", "var", "proc", "sys", "boot", "dev", "root"]);
}

#[cfg(unix)]
#[test]
fn a_path_is_a_unix_system_path_when_its_first_component_is_one_of_the_twelve_directories() {
    for dir in UNIX_SYSTEM_DIRS {
        for text in [format!("/{dir}"), format!("/{dir}/"), format!("/{dir}/child"), format!("/{dir}/a/b/c"), format!("/./{dir}/x"), format!("//{dir}/x")] {
            assert!(is_unix_system_path(Path::new(&text)), "{text}");
        }
        // Dot-dot is resolved by the text alone: no symlink is involved, so `..` cannot hide the directory.
        assert!(is_unix_system_path(Path::new(&format!("/tmp/../{dir}/x"))), "/tmp/../{dir}/x");
        assert!(is_unix_system_path(Path::new(&format!("/{dir}/../{dir}"))), "/{dir}/../{dir}");
    }
}

#[cfg(unix)]
#[test]
fn a_unix_system_path_is_compared_by_whole_case_sensitive_components() {
    for fine in ["/etcetera", "/etc-old/x", "/usr2", "/binary", "/Etc", "/ETC/passwd", "/Usr/bin", "/tmp", "/tmp/x", "/home/aether/project",
        "/home/aether/etc", "/home/aether/usr/bin", "/tmp/var/x", "/", "/tmp/..", "/mnt/c/etc", "relative/etc", "etc", ""] {
        assert!(!is_unix_system_path(Path::new(fine)), "{fine:?}");
    }
}

#[cfg(windows)]
#[test]
fn a_windows_path_is_never_a_unix_system_path() {
    for text in ["/etc", "/usr/bin", r"\etc", r"C:\etc", r"C:\usr\bin"] {
        assert!(!is_unix_system_path(Path::new(text)), "{text}");
    }
}
