//! Where Aether keeps its own files on each platform. One place answers, so no module reads `LOCALAPPDATA` or an XDG
//! variable on its own.
//!
//! | Folder            | Windows                                 | Linux and other Unix                                   |
//! |-------------------|-----------------------------------------|--------------------------------------------------------|
//! | `data_root`       | `%APPDATA%\dev.diegocortes.agentradar`  | `$XDG_DATA_HOME/aether`, else `~/.local/share/aether`  |
//! | `local_state_dir` | `%LOCALAPPDATA%\agent-radar`            | `$XDG_STATE_HOME/aether`, else `~/.local/state/aether` |
//! | `runtime_dir`     | `local_state_dir`                       | `$XDG_RUNTIME_DIR/aether`, else `local_state_dir`      |
//!
//! Nothing here creates, reads or opens a folder: the functions only spell paths. The Windows names are data contracts
//! every existing install already uses, so they never change. A variable that is unset, empty or not an absolute path
//! counts as missing, as the XDG Base Directory specification requires.
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// The folder under Roaming AppData every existing Windows install uses (pinned by `tui/root/tests.rs`).
pub(crate) const WINDOWS_DATA_IDENTIFIER: &str = "dev.diegocortes.agentradar";
/// The folder under Local AppData every existing Windows install uses.
pub(crate) const WINDOWS_STATE_NAME: &str = "agent-radar";
/// The folder under each XDG base directory.
pub(crate) const UNIX_NAME: &str = "aether";
/// `std::env::consts::OS` on macOS.
const MACOS: &str = "macos";

/// How a variable is read: the process environment in production, a closure in tests.
pub(crate) type Lookup<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The variable as a folder, only when it is set, not empty and starts at a root.
fn rooted(env: Lookup, name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env(name).filter(|value| !value.is_empty())?);
    path.has_root().then_some(path)
}

/// `$<variable>/aether`, else `$HOME/<fallback...>/aether`.
fn xdg(env: Lookup, variable: &str, fallback: &[&str]) -> Option<PathBuf> {
    let base = rooted(env, variable).or_else(|| {
        let mut home = rooted(env, "HOME")?;
        home.extend(fallback);
        Some(home)
    })?;
    Some(base.join(UNIX_NAME))
}

/// `$XDG_DATA_HOME/aether`, else `~/.local/share/aether` (on macOS `~/Library/Application Support/aether`).
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn unix_data_root(env: Lookup) -> Option<PathBuf> {
    unix_data_root_for(std::env::consts::OS, env)
}

/// `unix_data_root` for the named OS (`std::env::consts::OS`): only `"macos"` differs, and only when `XDG_DATA_HOME` is
/// unusable. The OS is a value, not a `cfg`, so every platform compiles and tests the macOS answer.
pub(crate) fn unix_data_root_for(os: &str, env: Lookup) -> Option<PathBuf> {
    if os == MACOS { xdg(env, "XDG_DATA_HOME", &["Library", "Application Support"]) } else { xdg(env, "XDG_DATA_HOME", &[".local", "share"]) }
}

/// `$XDG_CACHE_HOME/aether`, else `~/.cache/aether` (on macOS `~/Library/Caches/aether`) for the named OS.
#[allow(dead_code)] // Nothing caches yet; the macOS layout is decided here so the first caller cannot pick another.
pub(crate) fn unix_cache_dir_for(os: &str, env: Lookup) -> Option<PathBuf> {
    if os == MACOS { xdg(env, "XDG_CACHE_HOME", &["Library", "Caches"]) } else { xdg(env, "XDG_CACHE_HOME", &[".cache"]) }
}

/// `$XDG_STATE_HOME/aether`, else `~/.local/state/aether`.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn unix_state_dir(env: Lookup) -> Option<PathBuf> {
    xdg(env, "XDG_STATE_HOME", &[".local", "state"])
}

/// `$XDG_RUNTIME_DIR/aether`, else the state folder when the variable is missing or empty.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn unix_runtime_dir(env: Lookup) -> Option<PathBuf> {
    rooted(env, "XDG_RUNTIME_DIR").map(|dir| dir.join(UNIX_NAME)).or_else(|| unix_state_dir(env))
}

/// `%LOCALAPPDATA%\agent-radar`, only when the variable holds an absolute path.
pub(crate) fn windows_state_dir(local_app_data: Option<OsString>) -> Option<PathBuf> {
    let path = PathBuf::from(local_app_data.filter(|value| !value.is_empty())?);
    path.is_absolute().then(|| path.join(WINDOWS_STATE_NAME))
}

/// The system directories no tool of Aether reads, writes or works in on Unix: each one itself and everything under it.
/// One list for every guard (`assistant/lookups/local.rs`, `assistant/actions/folders.rs`, `aether/workspace.rs`,
/// `aether/edit/paths.rs`), so they cannot drift. The Windows guards keep their own lists.
pub(crate) const UNIX_SYSTEM_DIRS: [&str; 12] = ["etc", "usr", "bin", "sbin", "lib", "lib64", "var", "proc", "sys", "boot", "dev", "root"];

/// The macOS system directories, refused on every Unix: `/System`, `/Library` and `/Applications` hold the OS and its apps
/// and `/cores` holds crash dumps. `/private` is handled apart (`private_system_path`): only where `/etc` and `/var` really
/// live, so `/tmp` (`/private/tmp`) and the per-user temp folders (`/private/var/folders`) stay usable, as `/tmp` is on
/// Linux. `/Volumes` is not refused: external disks mount there, like `/mnt` and `/media` on Linux. They do not exist on
/// Linux, so refusing them there costs nothing and spares a run-time OS switch.
/// Compared ASCII case-insensitively: the default macOS volume is case-insensitive, so `/system` is `/System`.
pub(crate) const MACOS_SYSTEM_DIRS: [&str; 4] = ["System", "Library", "Applications", "cores"];

/// `/private` itself, `/private/etc` and `/private/var` with what is under them, except the temp folders `/private/var/folders`.
fn private_system_path(parts: &[&std::ffi::OsStr]) -> bool {
    let name = |at: usize| parts.get(at).and_then(|part| part.to_str());
    let is = |at: usize, wanted: &str| name(at).is_some_and(|part| part.eq_ignore_ascii_case(wanted));
    if !is(0, "private") { return false; }
    match name(1) {
        None => true,
        Some(_) if is(1, "etc") => true,
        Some(_) if is(1, "var") => !is(2, "folders"),
        Some(_) => false,
    }
}

/// `path` with `.` and `..` resolved by text, as the components it names.
fn clean_components(path: &Path) -> Vec<&std::ffi::OsStr> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => parts.push(name),
            Component::ParentDir => { parts.pop(); }
            _ => {}
        }
    }
    parts
}

/// The text rule behind `is_unix_system_path`, with no OS check so every platform can test it: `path` starts at a root and
/// its first component, after resolving `.` and `..` by text, is one of `UNIX_SYSTEM_DIRS` (whole components, case-sensitive)
/// or one of `MACOS_SYSTEM_DIRS` (case-insensitive).
pub(crate) fn system_dir_path(path: &Path) -> bool {
    if !path.has_root() { return false; }
    let parts = clean_components(path);
    let Some(first) = parts.first().and_then(|first| first.to_str()) else { return false };
    UNIX_SYSTEM_DIRS.contains(&first) || MACOS_SYSTEM_DIRS.iter().any(|dir| dir.eq_ignore_ascii_case(first)) || private_system_path(&parts)
}

/// `true` on Unix when `path` is absolute and its first component, after resolving `.` and `..` by text, is one of
/// `UNIX_SYSTEM_DIRS` or `MACOS_SYSTEM_DIRS`. Whole components (`/etcetera` is not `/etc`); the Linux names are
/// case-sensitive (`/Etc` is not `/etc`). The bare root `/` is not answered here (every guard already refuses it as a
/// drive root). Callers pass real paths wherever they have them, so a link into one of these folders is caught as the
/// folder it leads to. Always `false` on Windows.
pub(crate) fn is_unix_system_path(path: &Path) -> bool {
    cfg!(unix) && system_dir_path(path)
}

/// `true` when `os` is macOS and `path` is the user's `~/Library` (from `HOME`) or anything under it (except cloud-synced folders under `CloudStorage` and iCloud Drive): application data,
/// preferences and the keychains live there, so it is no working root. Whole components, `Library` case-insensitive,
/// `.` and `..` resolved by text. Off macOS `~/Library` is an ordinary folder.
pub(crate) fn user_library_path(os: &str, path: &Path, env: Lookup) -> bool {
    if os != MACOS || !path.has_root() { return false; }
    let Some(home) = rooted(env, "HOME") else { return false };
    let home = clean_components(&home);
    let wanted = clean_components(path);
    let named = |at: usize, name: &str| wanted.get(at).and_then(|part| part.to_str()).is_some_and(|part| part.eq_ignore_ascii_case(name));
    let library = wanted.len() > home.len() && wanted.starts_with(&home) && named(home.len(), "Library");
    // Cloud-synced folders (Dropbox, OneDrive, Google Drive under CloudStorage; iCloud Drive) hold the user's projects.
    let synced = (named(home.len() + 1, "CloudStorage") && wanted.len() > home.len() + 2)
        || (named(home.len() + 1, "Mobile Documents") && named(home.len() + 2, "com~apple~CloudDocs"));
    library && !synced
}

/// The folder each of these resolves to, spelled and (when it exists) real: Aether's own data, state and runtime folders.
/// The real spellings cost a system call each and a listing asks for every entry, so they are kept for a few seconds per
/// environment; the spelled folders are always recomputed.
#[cfg(unix)]
fn aether_folders(env: Lookup) -> Vec<PathBuf> {
    type Key = Vec<Option<OsString>>;
    static REAL: std::sync::Mutex<Option<(Key, std::time::Instant, Vec<PathBuf>)>> = std::sync::Mutex::new(None);
    const KEEP: std::time::Duration = std::time::Duration::from_secs(5);
    let mut folders = Vec::new();
    if let Some(home) = rooted(env, "HOME") {
        // The literal folders under the home folder, whatever an XDG variable says now.
        folders.extend([[".local", "share"], [".local", "state"]].map(|base| home.join(base[0]).join(base[1]).join(UNIX_NAME)));
    }
    folders.extend([unix_data_root(env), unix_state_dir(env), unix_runtime_dir(env)].into_iter().flatten());
    let key: Key = ["HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"].iter().map(|name| env(name)).collect();
    let mut cached = REAL.lock().unwrap_or_else(|e| e.into_inner());
    let real = match cached.as_ref() {
        Some((seen, at, real)) if *seen == key && at.elapsed() < KEEP => real.clone(),
        _ => {
            let real: Vec<PathBuf> = folders.iter().filter_map(|folder| folder.canonicalize().ok()).collect();
            *cached = Some((key, std::time::Instant::now(), real.clone()));
            real
        }
    };
    folders.extend(real);
    folders
}

/// `true` when `path` is the user's `~/Library` on macOS (`user_library_path`), or on Unix when it is absolute and is, or is under, a folder of Aether's own: `~/.local/share/aether` and
/// `~/.local/state/aether`, and the data, state and runtime folders this process resolves to (an `XDG_DATA_HOME`,
/// `XDG_STATE_HOME` or `XDG_RUNTIME_DIR` override moves them). It is what the `appdata` component of the Windows guards does
/// for `%APPDATA%`: the assistant's local reads, folder actions, working roots and edit targets stay out of the database
/// with the chat history. Whole components, case-sensitive, `.` and `..` resolved by text; each folder is compared as spelled
/// and as it really is on disk, so callers pass real paths wherever they have them. A sibling such as
/// `~/.local/share/aether-notes` is not Aether's. Always `false` on Windows, whose guards keep their own rule.
pub(crate) fn is_aether_data_path(path: &Path) -> bool {
    if user_library_path(std::env::consts::OS, path, &process_env) { return true; }
    #[cfg(unix)]
    return is_aether_data_path_in(path, &process_env);
    #[cfg(not(unix))]
    return false;
}

/// `is_aether_data_path` over an injected environment.
#[cfg(unix)]
pub(crate) fn is_aether_data_path_in(path: &Path, env: Lookup) -> bool {
    if !path.is_absolute() { return false; }
    let wanted = clean_components(path);
    aether_folders(env).iter().any(|folder| {
        let folder = clean_components(folder);
        !folder.is_empty() && wanted.starts_with(&folder)
    })
}

/// Runs `body` with `env` standing in for the process environment on this thread only, so a test can try an XDG override
/// without touching the variables the other tests read.
#[cfg(all(test, unix))]
pub(crate) fn with_env_for_test<T>(env: impl Fn(&str) -> Option<OsString> + 'static, body: impl FnOnce() -> T) -> T {
    TEST_ENV.with(|slot| *slot.borrow_mut() = Some(Box::new(env)));
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) { TEST_ENV.with(|slot| *slot.borrow_mut() = None); }
    }
    let _restore = Restore;
    body()
}

#[cfg(all(test, unix))]
thread_local! {
    static TEST_ENV: std::cell::RefCell<Option<Box<dyn Fn(&str) -> Option<OsString>>>> = const { std::cell::RefCell::new(None) };
}

/// The file name of a native executable: `name.exe` on Windows, `name` elsewhere.
pub(crate) fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

static APP: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The program as the user started it. What it launches is made from that one, also by the process that carries the orders,
/// which runs from a copy and says of which (`stand_in_for`).
pub(crate) fn app_exe() -> std::io::Result<PathBuf> {
    match APP.get() {
        Some(app) if app.is_file() => Ok(app.clone()),
        _ => std::env::current_exe(),
    }
}

/// This process is a copy of `app`.
pub(crate) fn stand_in_for(app: PathBuf) { let _ = APP.set(app); }

fn process_env(name: &str) -> Option<OsString> {
    #[cfg(all(test, unix))]
    if let Some(value) = TEST_ENV.with(|slot| slot.borrow().as_ref().map(|env| env(name))) {
        return value;
    }
    std::env::var_os(name)
}

/// The data root of this user (the observer's database, the TUI's settings, the image pastes); `None` when the
/// platform cannot answer.
pub(crate) fn data_root() -> Option<PathBuf> {
    #[cfg(windows)]
    return windows::roaming_app_data().map(|base| base.join(WINDOWS_DATA_IDENTIFIER));
    #[cfg(unix)]
    return unix_data_root(&process_env);
}

/// The folder of per-machine state (the terminal host, verify snapshots, provider workspaces).
pub(crate) fn local_state_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return windows_state_dir(std::env::var_os("LOCALAPPDATA"));
    #[cfg(unix)]
    return unix_state_dir(&process_env);
}

/// `local_state_dir`, or the same folder name under the temporary directory when the platform gives none.
pub(crate) fn local_state_dir_or_temp() -> PathBuf {
    local_state_dir().unwrap_or_else(|| std::env::temp_dir().join(if cfg!(windows) { WINDOWS_STATE_NAME } else { UNIX_NAME }))
}

/// The folder of sockets and locks that live only while the user is logged in. Callers create it owner-only (`0700`).
#[allow(dead_code)] // Its first callers are the Unix instance lock and the observer's socket.
pub(crate) fn runtime_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return local_state_dir();
    #[cfg(unix)]
    return unix_runtime_dir(&process_env);
}

#[cfg(windows)]
pub(crate) mod windows {
    //! The contract: `SHGetKnownFolderPath(FOLDERID_RoamingAppData, 0, null)` (what `dirs::data_dir()` calls on
    //! Windows, `dirs-6.0.0/src/win.rs`, `dirs-sys-0.5.0::known_folder`), with the returned buffer freed by
    //! `CoTaskMemFree`: no canonicalization, case folding or trailing separator. The pipe label is a hash of the exact
    //! spelling, so a different spelling would silently point the terminal at another observer.
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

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

    /// `FOLDERID_Startup` {B97D20BB-F46A-4C97-BA10-5E3608430854}.
    const FOLDERID_STARTUP: Guid = Guid {
        data1: 0xB97D_20BB,
        data2: 0xF46A,
        data3: 0x4C97,
        data4: [0xBA, 0x10, 0x5E, 0x36, 0x08, 0x43, 0x08, 0x54],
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
    pub(crate) fn roaming_app_data() -> Option<PathBuf> { known_folder(&FOLDERID_ROAMING_APP_DATA) }

    /// The folder of what starts with this user's session, or `None` when the shell cannot answer.
    pub(crate) fn startup() -> Option<PathBuf> { known_folder(&FOLDERID_STARTUP) }

    fn known_folder(folder: &Guid) -> Option<PathBuf> {
        let mut raw: *mut u16 = std::ptr::null_mut();
        // KF_FLAG_DEFAULT (0) and no token: the current user, exactly like `dirs`.
        let result = unsafe { SHGetKnownFolderPath(folder, 0, std::ptr::null_mut(), &mut raw) };
        let buffer = Buffer(raw);
        if result != 0 || buffer.0.is_null() { return None; }
        let mut len = 0;
        // NUL-terminated UTF-16 owned by the shell; read only up to the terminator.
        while unsafe { *buffer.0.add(len) } != 0 { len += 1; }
        let wide = unsafe { std::slice::from_raw_parts(buffer.0, len) };
        Some(PathBuf::from(std::ffi::OsString::from_wide(wide)))
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
pub(crate) mod fixture;
