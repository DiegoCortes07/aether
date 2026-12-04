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

#[cfg(unix)]
mod aether_data {
    use super::*;
    use crate::platform_paths::fixture::{Fixture, Mode};

    #[test]
    fn aether_own_folders_are_refused_as_themselves_and_for_anything_under_them_with_and_without_an_xdg_override() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            let env = fx.env(mode);
            for folder in fx.protected(mode) {
                let detour = fx.base.join("home/projects/../../").join(folder.strip_prefix(&fx.base).unwrap());
                for text in [folder.clone(), folder.join("child"), folder.join("a/b/c.txt"), folder.join("./x"), folder.join("../aether/x"), detour] {
                    assert!(is_aether_data_path_in(&text, &env), "{mode:?} {text:?}");
                }
            }
        }
    }

    #[test]
    fn the_literal_folders_stay_protected_when_an_override_moves_the_resolved_ones() {
        let fx = Fixture::new();
        let env = fx.env(Mode::Xdg);
        assert_eq!(unix_data_root(&env), Some(fx.base.join("xdg-data/aether")));
        for folder in [".local/share/aether", ".local/state/aether"] {
            assert!(is_aether_data_path_in(&fx.home.join(folder).join("x"), &env), "{folder}");
        }
    }

    #[test]
    fn a_sibling_a_parent_and_a_relative_or_unrelated_path_are_not_aether_s() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            let env = fx.env(mode);
            for folder in fx.allowed(mode) {
                assert!(!is_aether_data_path_in(&folder, &env), "{mode:?} {folder:?}");
                assert!(!is_aether_data_path_in(&folder.join("notes.txt"), &env), "{mode:?} {folder:?}");
            }
            for fine in [fx.home.clone(), fx.home.join(".local"), fx.home.join(".local/share"), fx.home.join(".local/state"), fx.base.join("xdg-data"),
                fx.home.join(".local/share/Aether"), fx.home.join(".local/share/aether.d"), fx.home.join("aether"), PathBuf::from("/"), PathBuf::from("/tmp")] {
                assert!(!is_aether_data_path_in(&fine, &env), "{mode:?} {fine:?}");
            }
            for relative in [".local/share/aether", "aether", "", "./.local/share/aether/x"] {
                assert!(!is_aether_data_path_in(Path::new(relative), &env), "{relative:?} is not absolute");
            }
        }
    }

    #[test]
    fn the_real_spelling_of_a_link_to_aether_s_folder_and_of_a_linked_data_folder_is_protected() {
        let fx = Fixture::new();
        let env = fx.env(Mode::Plain);
        std::os::unix::fs::symlink(fx.home.join(".local/share/aether"), fx.base.join("alias")).unwrap();
        let real = fx.base.join("alias").canonicalize().unwrap();
        assert!(is_aether_data_path_in(&real.join("aether.db"), &env));
        // The data folder reached through a linked parent: the real folder counts as well as the spelled one.
        let linked_home = fx.base.join("linked-home");
        std::fs::create_dir_all(&linked_home).unwrap();
        std::os::unix::fs::symlink(fx.base.join("xdg-data"), linked_home.join("data")).unwrap();
        let (home, through) = (fx.home.clone(), linked_home.join("data"));
        let linked = move |name: &str| match name {
            "XDG_DATA_HOME" => Some(through.clone().into_os_string()),
            "HOME" => Some(home.clone().into_os_string()),
            _ => None,
        };
        assert!(is_aether_data_path_in(&fx.base.join("xdg-data/aether/aether.db"), &linked), "the real spelling of a linked folder");
        assert!(is_aether_data_path_in(&linked_home.join("data/aether/aether.db"), &linked), "the spelling through the link");
    }

    #[test]
    fn without_a_home_or_with_a_relative_one_nothing_is_protected_and_nothing_panics() {
        let none = |_: &str| None;
        assert!(!is_aether_data_path_in(Path::new("/home/u/.local/share/aether/x"), &none));
        let relative_home = |name: &str| (name == "HOME").then(|| OsString::from(".local"));
        assert!(!is_aether_data_path_in(Path::new("/home/u/.local/share/aether/x"), &relative_home));
    }

    #[test]
    fn the_process_answer_follows_the_injected_environment_on_this_thread_only() {
        let fx = Fixture::new();
        let inside = fx.home.join(".local/share/aether/aether.db");
        assert!(!is_aether_data_path(&inside), "the real environment knows nothing of this scratch home");
        crate::platform_paths::with_env_for_test(fx.env(Mode::Plain), || {
            assert!(is_aether_data_path(&inside));
            assert_eq!(data_root(), Some(fx.home.join(".local/share/aether")));
            assert!(!is_aether_data_path(&fx.home.join("projects/app/lib.rs")));
        });
        assert_ne!(data_root(), Some(fx.home.join(".local/share/aether")), "the override is gone after the scope");
    }
}

#[cfg(windows)]
#[test]
fn on_windows_nothing_is_an_aether_data_path_because_the_appdata_component_keeps_its_own_rule() {
    for text in [r"C:\Users\u\.local\share\aether", r"C:\Users\u\.local\state\aether\x", r"C:\Users\u\AppData\Roaming\dev.diegocortes.agentradar", "/home/u/.local/share/aether"] {
        assert!(!is_aether_data_path(Path::new(text)), "{text}");
    }
}

// macOS (S1): chosen at run time from the OS name, so these run on every platform.

#[test]
fn on_macos_the_data_and_cache_roots_are_xdg_when_absolute_else_under_library() {
    let set = env(&[("XDG_DATA_HOME", "/data"), ("XDG_CACHE_HOME", "/cache"), ("HOME", "/Users/u")]);
    assert_eq!(unix_data_root_for("macos", &set), Some(path(&["/data", "aether"])));
    assert_eq!(unix_cache_dir_for("macos", &set), Some(path(&["/cache", "aether"])));
    let home_only = env(&[("HOME", "/Users/u")]);
    assert_eq!(unix_data_root_for("macos", &home_only), Some(path(&["/Users/u", "Library", "Application Support", "aether"])));
    assert_eq!(unix_cache_dir_for("macos", &home_only), Some(path(&["/Users/u", "Library", "Caches", "aether"])));
    let bad = env(&[("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", ""), ("HOME", "/Users/u")]);
    assert_eq!(unix_data_root_for("macos", &bad), unix_data_root_for("macos", &home_only));
    assert_eq!(unix_cache_dir_for("macos", &bad), unix_cache_dir_for("macos", &home_only));
    assert_eq!(unix_data_root_for("macos", &env(&[])), None);
    assert_eq!(unix_cache_dir_for("macos", &env(&[("HOME", "rel")])), None);
}

#[test]
fn on_linux_and_other_systems_the_roots_are_exactly_the_xdg_ones() {
    for os in ["linux", "freebsd", "windows", ""] {
        let set = env(&[("XDG_DATA_HOME", "/data"), ("XDG_CACHE_HOME", "/cache"), ("HOME", "/home/u")]);
        assert_eq!(unix_data_root_for(os, &set), unix_data_root(&set), "{os}");
        assert_eq!(unix_data_root_for(os, &set), Some(path(&["/data", "aether"])), "{os}");
        assert_eq!(unix_cache_dir_for(os, &set), Some(path(&["/cache", "aether"])), "{os}");
        let home_only = env(&[("HOME", "/home/u")]);
        assert_eq!(unix_data_root_for(os, &home_only), Some(path(&["/home/u", ".local", "share", "aether"])), "{os}");
        assert_eq!(unix_cache_dir_for(os, &home_only), Some(path(&["/home/u", ".cache", "aether"])), "{os}");
        assert_eq!(unix_data_root_for(os, &env(&[])), None, "{os}");
        assert_eq!(unix_cache_dir_for(os, &env(&[])), None, "{os}");
    }
}

#[test]
fn the_macos_system_directories_are_these_four_plus_the_system_part_of_private() {
    assert_eq!(MACOS_SYSTEM_DIRS, ["System", "Library", "Applications", "cores"]);
}

#[test]
fn private_is_refused_only_where_the_system_lives_and_temp_folders_and_external_disks_stay_usable() {
    for refused in ["/private", "/private/etc", "/private/etc/hosts", "/Private/ETC", "/private/var", "/private/var/db/x", "/private/var/root"] {
        assert!(system_dir_path(Path::new(refused)), "{refused}");
    }
    // /tmp and the per-user temp folders are /private/tmp and /private/var/folders on macOS; external disks mount in /Volumes.
    for fine in ["/private/tmp/proj", "/private/var/folders/ab/T/proj", "/Volumes/Disk/proj", "/volumes/x"] {
        assert!(!system_dir_path(Path::new(fine)), "{fine}");
    }
}

#[test]
fn each_macos_system_directory_is_refused_as_a_root_and_for_everything_under_it() {
    for dir in MACOS_SYSTEM_DIRS {
        for text in [format!("/{dir}"), format!("/{dir}/"), format!("/{dir}/child"), format!("/./{dir}/x"), format!("/tmp/../{dir}/x")] {
            assert!(system_dir_path(Path::new(&text)), "{text}");
        }
    }
    for text in ["/private/etc/hosts", "/System/Library/Fonts", "/Library/Fonts", "/Applications/App.app"] {
        assert!(system_dir_path(Path::new(text)), "{text}");
    }
    // The default macOS volume is case-insensitive, so a different case must not slip through.
    assert!(system_dir_path(Path::new("/system/x")) && system_dir_path(Path::new("/APPLICATIONS")));
}

#[test]
fn user_folders_and_look_alikes_are_not_system_paths() {
    for fine in ["/Users/x/Projects", "/Users/x", "/Users", "/home/x/Library", "/tmp", "/Systems", "/privately", "/cores2", "/Volumes2/x",
        "/Users/x/Volumes", "/", "/tmp/..", "relative/System", "System", ""] {
        assert!(!system_dir_path(Path::new(fine)), "{fine:?}");
    }
    // The twelve existing refusals are untouched.
    for dir in UNIX_SYSTEM_DIRS {
        assert!(system_dir_path(Path::new(&format!("/{dir}/x"))), "/{dir}/x");
    }
    assert!(!system_dir_path(Path::new("/Etc")), "the Linux names stay case-sensitive");
}

#[cfg(unix)]
#[test]
fn the_public_unix_guard_refuses_the_macos_directories_on_every_unix() {
    for text in ["/System", "/Library/x", "/private/etc", "/Applications", "/cores"] {
        assert!(is_unix_system_path(Path::new(text)), "{text}");
    }
    assert!(!is_unix_system_path(Path::new("/Volumes/x")) && !is_unix_system_path(Path::new("/private/tmp/x")));
    assert!(!is_unix_system_path(Path::new("/Users/x/Projects")));
}

#[cfg(windows)]
#[test]
fn a_windows_path_is_never_a_macos_system_path_for_the_public_guard() {
    for text in ["/System", "/Library", r"C:\Library", r"C:\Applications"] {
        assert!(!is_unix_system_path(Path::new(text)), "{text}");
    }
}

#[test]
fn on_macos_the_users_own_library_is_refused_as_a_root_and_nothing_else_of_theirs() {
    let home = env(&[("HOME", "/Users/x")]);
    for text in ["/Users/x/Library", "/Users/x/Library/", "/Users/x/Library/Preferences/a.plist", "/Users/x/./Library/x", "/Users/x/Projects/../Library/x", "/Users/x/library"] {
        assert!(user_library_path("macos", Path::new(text), &home), "{text}");
    }
    for fine in ["/Users/x", "/Users/x/Projects", "/Users/x/Projects/Library", "/Users/y/Library", "/Users/xy/Library", "/Library", "relative/Library", ""] {
        assert!(!user_library_path("macos", Path::new(fine), &home), "{fine:?}");
    }
    // Cloud-synced folders live under ~/Library on current macOS; they hold the user's projects, not app data.
    for synced in ["/Users/x/Library/CloudStorage/Dropbox/proj", "/Users/x/Library/CloudStorage/OneDrive-Personal/p", "/Users/x/Library/Mobile Documents/com~apple~CloudDocs/proj"] {
        assert!(!user_library_path("macos", Path::new(synced), &home), "{synced}");
    }
    for still in ["/Users/x/Library/CloudStorage", "/Users/x/Library/Mobile Documents", "/Users/x/Library/Mobile Documents/com~apple~Notes/x"] {
        assert!(user_library_path("macos", Path::new(still), &home), "{still}");
    }
    assert!(!user_library_path("macos", Path::new("/Users/x/Library"), &env(&[])), "no home, nothing to protect");
    assert!(!user_library_path("macos", Path::new("/Users/x/Library"), &env(&[("HOME", "Users/x")])));
}

#[test]
fn off_macos_a_folder_called_library_in_the_home_is_an_ordinary_folder() {
    let home = env(&[("HOME", "/home/x")]);
    for os in ["linux", "windows", "freebsd"] {
        assert!(!user_library_path(os, Path::new("/home/x/Library/books"), &home), "{os}");
    }
}
