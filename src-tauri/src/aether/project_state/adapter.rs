//! Isolated Git metadata adapter. Source configuration is queried only for bounded scalars;
//! source-configured filters, hooks, includes and remotes are never installed or executed.
use std::{io::{Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};

#[derive(Clone, Debug)]
pub(in crate::aether) struct Facts {
    pub branch: String,
    pub commit: String,
    pub changes: Vec<String>,
    pub limited: bool,
    pub reasons: Vec<&'static str>,
}

struct Owned(PathBuf);
impl Drop for Owned { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn plain(path: &Path, directory: bool) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false; };
    if meta.file_type().is_symlink() || meta.is_dir() != directory { return false; }
    #[cfg(windows)] { use std::os::windows::fs::MetadataExt; if meta.file_attributes() & 0x400 != 0 { return false; } }
    true
}
#[cfg(windows)]
fn pin_config(path: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(1 | 4).custom_flags(0x0020_0000).open(path).ok()
}
#[cfg(not(windows))]
fn pin_config(path: &Path) -> Option<std::fs::File> { std::fs::File::open(path).ok() }

// Compare open-file identity as well as revisions: timestamps alone cannot prove
// that a concurrently replaced pathname still names the object we queried.
#[cfg(windows)]
pub(in crate::aether) fn file_identity(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Info {
        attributes: u32, creation: [u32; 2], access: [u32; 2], write: [u32; 2],
        volume: u32, size_high: u32, size_low: u32, links: u32, index_high: u32, index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" { fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut Info) -> i32; }
    // The API writes exactly one initialized Info for this live borrowed handle.
    let mut info = std::mem::MaybeUninit::<Info>::uninit();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 { return None; }
    let info = unsafe { info.assume_init() };
    let index = (u64::from(info.index_high) << 32) | u64::from(info.index_low);
    (index != 0).then_some((u64::from(info.volume), index))
}

#[cfg(unix)]
pub(in crate::aether) fn file_identity(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().ok()?;
    Some((metadata.dev(), metadata.ino()))
}

struct BoundConfig {
    file: std::fs::File,
    path: PathBuf,
    identity: (u64, u64),
    revision: (u64, std::time::SystemTime, Option<std::time::SystemTime>),
    #[cfg(unix)]
    change: (i64, i64),
}

impl BoundConfig {
    fn open(path: &Path) -> Option<Self> {
        if !plain(path, false) { return None; }
        let file = pin_config(path)?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 256 * 1024 { return None; }
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if metadata.file_attributes() & 0x400 != 0 { return None; } }
        #[cfg(unix)]
        let change = { use std::os::unix::fs::MetadataExt; (metadata.ctime(), metadata.ctime_nsec()) };
        let bound = Self {
            identity: file_identity(&file)?,
            revision: (metadata.len(), metadata.modified().ok()?, metadata.created().ok()),
            #[cfg(unix)] change,
            file, path: path.to_path_buf(),
        };
        bound.valid().then_some(bound)
    }

    fn valid(&self) -> bool {
        let Some(current) = pin_config(&self.path) else { return false; };
        let Ok(metadata) = self.file.metadata() else { return false; };
        if !metadata.is_file() || metadata.len() > 256 * 1024 || !plain(&self.path, false)
            || file_identity(&current) != Some(self.identity) || file_identity(&self.file) != Some(self.identity)
            || (metadata.len(), metadata.modified().ok(), metadata.created().ok()) != (self.revision.0, Some(self.revision.1), self.revision.2) { return false; }
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if metadata.file_attributes() & 0x400 != 0 { return false; } }
        #[cfg(unix)]
        { use std::os::unix::fs::MetadataExt; if (metadata.ctime(), metadata.ctime_nsec()) != self.change { return false; } }
        true
    }

    fn input(&mut self) -> Option<std::fs::File> {
        if !self.valid() { return None; }
        // Duplicates share the seek position; all reads are serialized by &mut self.
        self.file.seek(SeekFrom::Start(0)).ok()?;
        self.file.try_clone().ok()
    }
}

fn read_limited(path: &Path, max: u64) -> Option<Vec<u8>> {
    if !plain(path, false) { return None; }
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(1).custom_flags(0x0020_0000).open(path).ok()?
    };
    #[cfg(not(windows))]
    let file = std::fs::File::open(path).ok()?;
    if !plain(path, false) { return None; }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// Build only our own metadata. Source config, hooks, includes and remotes are never copied.
fn isolated(dir: &Path) -> Option<(Owned, PathBuf)> {
    let source = dir.join(".git");
    if !plain(&source, true) || !plain(&source.join("objects"), true) { return None; }
    let head = read_limited(&source.join("HEAD"), 4096)?;
    let text = std::str::from_utf8(&head).ok()?.trim();
    let branch = text.strip_prefix("ref: ").unwrap_or("");
    if !branch.is_empty() && (branch.len() > 1024 || branch.split('/').count() > 32 || !branch.starts_with("refs/heads/") || branch.contains("..") || branch.contains('\\') || branch.chars().any(|c| c.is_control() || c == ':') || branch.split('/').any(|c| c.is_empty() || c == ".")) { return None; }
    let index = read_limited(&source.join("index"), 16 * 1024 * 1024)?;
    let path = std::env::temp_dir().join(format!("aether-git-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).ok()?;
    let owned = Owned(path);
    std::fs::create_dir(owned.0.join("objects")).ok()?;
    std::fs::create_dir(owned.0.join("refs")).ok()?;
    std::fs::create_dir(owned.0.join("home")).ok()?;
    std::fs::write(owned.0.join("config"), "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tfilemode = false\n\tautocrlf = false\n").ok()?;
    std::fs::write(owned.0.join("HEAD"), &head).ok()?;
    std::fs::write(owned.0.join("index"), index).ok()?;
    if !branch.is_empty() {
        let ref_path = source.join(branch);
        let mut prefix = source.clone();
        let mut ref_pins = Vec::new();
        for part in branch.split('/').take(branch.split('/').count() - 1) {
            prefix.push(part);
            match std::fs::symlink_metadata(&prefix) {
                Ok(_) if plain(&prefix, true) => {
                    ref_pins.extend(super::pin_existing_path(&prefix)?);
                    if !plain(&prefix, true) { return None; }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                _ => return None,
            }
        }
        let contents = match read_limited(&ref_path, 4096) {
            Some(contents) => contents,
            None if std::fs::symlink_metadata(&ref_path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) => {
                let packed = read_limited(&source.join("packed-refs"), 1024 * 1024)?;
                let text = std::str::from_utf8(&packed).ok()?;
                let mut matches = text.lines().filter_map(|line| {
                    let (hash, name) = line.split_once(' ')?;
                    (name == branch && matches!(hash.len(), 40 | 64) && hash.bytes().all(|c| c.is_ascii_hexdigit())).then_some(hash)
                });
                let hash = matches.next()?;
                if matches.next().is_some() { return None; }
                format!("{hash}\n").into_bytes()
            }
            None => return None,
        };
        let target = owned.0.join(branch);
        std::fs::create_dir_all(target.parent()?).ok()?;
        std::fs::write(target, contents).ok()?;
    }
    Some((owned, source.join("objects")))
}

#[derive(Clone)]
pub(in crate::aether) struct DiscoveryOrigins {
    pub home: PathBuf,
    pub xdg: PathBuf,
    pub system_config: PathBuf,
    pub system_attributes: PathBuf,
}

#[cfg(test)]
#[derive(Clone)]
pub(in crate::aether) enum TestSource {
    File(PathBuf),
    Discovery(DiscoveryOrigins),
}

#[derive(Clone)]
enum GlobalSource {
    /// Production delegates only fixed metadata queries to Git's normal global source.
    Runtime,
    /// Direct test observers remain hermetic unless explicitly given a synthetic source.
    None,
    #[cfg(test)]
    Fixture(PathBuf),
    #[cfg(test)]
    Discovery(DiscoveryOrigins),
}

fn run_inner(dir: &Path, meta: &Path, objects: &Path, args: &[&str], input: Option<Vec<u8>>, discard: bool, origins: Option<&DiscoveryOrigins>, attribute_path_query: bool, config_input: Option<std::fs::File>) -> Option<(i32, String)> {
    let mut cmd = Command::new("git");
    // Do not inherit Git redirects, injected config, shell configuration or user config.
    cmd.env_clear();
    for name in ["PATH", "SYSTEMROOT", "WINDIR", "TEMP", "TMP"] { if let Some(value) = std::env::var_os(name) { cmd.env(name, value); } }
    cmd.env("GIT_DIR", meta).env("GIT_WORK_TREE", dir).env("GIT_OBJECT_DIRECTORY", objects)
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1").env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_TERMINAL_PROMPT", "0");
    // Startup never reads a profile or implicit attribute/ignore file. Config
    // metadata queries use a bound input handle or the explicit system scope.
    cmd.env("HOME", meta.join("home")).env("USERPROFILE", meta.join("home"))
        .env("XDG_CONFIG_HOME", meta.join("home"))
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" });
    if let Some(origins) = origins {
        cmd.env("HOME", &origins.home).env("USERPROFILE", &origins.home)
            .env("XDG_CONFIG_HOME", &origins.xdg)
            .env("GIT_CONFIG_SYSTEM", &origins.system_config);
    }
    // Only the runtime path-only `git var` query enables attribute discovery.
    // It never runs in fixture mode and does not load attribute contents.
    if attribute_path_query { cmd.env_remove("GIT_ATTR_NOSYSTEM"); }
    let stdin = match config_input {
        Some(file) if input.is_none() => Stdio::from(file),
        Some(_) => return None,
        None if input.is_some() => Stdio::piped(),
        None => Stdio::null(),
    };
    cmd
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"])
        .args(args).current_dir(dir).stdin(stdin)
        .stdout(if discard { Stdio::null() } else { Stdio::piped() }).stderr(Stdio::null());
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    let mut child = cmd.spawn().ok()?;
    let writer = input.map(|data| {
        let mut pipe = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || pipe.write_all(&data).is_ok())
    });
    // Drain even after the cap: a full pipe must not strand a child until shutdown.
    let reader = child.stdout.take().map(|mut output| std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut chunk = [0; 8192];
        while let Ok(n) = output.read(&mut chunk) {
            if n == 0 { break; }
            let room = 65537usize.saturating_sub(out.len());
            out.extend_from_slice(&chunk[..n.min(room)]);
        }
        out
    }));
    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if start.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(20)),
            _ => { super::super::workspace::kill_tree(&mut child); break -1; }
        }
    };
    let wrote = writer.map(|writer| writer.join().unwrap_or(false)).unwrap_or(true);
    let bytes = match reader { Some(reader) => reader.join().ok()?, None if discard => Vec::new(), None => return None };
    if !wrote || bytes.len() > 65536 { return None; }
    Some((code, String::from_utf8(bytes).ok()?))
}

fn run(dir: &Path, meta: &Path, objects: &Path, args: &[&str], input: Option<Vec<u8>>) -> Option<(i32, String)> {
    run_inner(dir, meta, objects, args, input, false, None, false, None)
}

fn successful(dir: &Path, meta: &Path, objects: &Path, args: &[&str], input: Option<Vec<u8>>) -> Option<String> {
    let (code, text) = run(dir, meta, objects, args, input)?;
    (code == 0).then_some(text)
}

/// Read one named scalar only. Includes are explicitly disabled and values are never logged.
fn scalar(dir: &Path, meta: &Path, objects: &Path, config: &mut BoundConfig, key: &str) -> Option<Option<String>> {
    let input = config.input()?;
    let (code, value) = run_inner(dir, meta, objects, &["config", "--file", "-", "--no-includes", "--get", key], None, false, None, false, Some(input))?;
    if !config.valid() { return None; }
    match code { 0 => Some(Some(value.trim().to_ascii_lowercase())), 1 => Some(None), _ => None }
}

fn config_has(dir: &Path, meta: &Path, objects: &Path, config: &mut BoundConfig, pattern: &str) -> Option<bool> {
    // Presence only: key names can contain conditional paths, so discard stdout.
    let input = config.input()?;
    let (code, _) = run_inner(dir, meta, objects, &["config", "--file", "-", "--no-includes", "--name-only", "--get-regexp", pattern], None, true, None, false, Some(input))?;
    if !config.valid() { return None; }
    match code { 0 => Some(true), 1 => Some(false), _ => None }
}

#[derive(Default)]
struct ConfigLayer {
    autocrlf: Option<String>,
    filemode: Option<String>,
    eol: Option<String>,
    includes: bool,
    attributes: bool,
    excludes: bool,
    guard: Option<BoundConfig>,
    absent: Option<PathBuf>,
}

/// Select the usual Git global files without reading their bodies in this process.
/// Git receives one bound-handle query at a time with inherited redirects cleared.
fn global_paths(source: &GlobalSource) -> Option<Vec<PathBuf>> {
    match source {
        GlobalSource::None => Some(Vec::new()),
        #[cfg(test)]
        GlobalSource::Fixture(path) => Some(vec![path.clone()]),
        GlobalSource::Runtime => {
            let home = std::env::var_os("HOME").filter(|v| !v.is_empty()).or_else(|| {
                if !cfg!(windows) { return None; }
                let from_drive = || {
                    let mut drive = std::env::var_os("HOMEDRIVE")?;
                    drive.push(std::env::var_os("HOMEPATH")?);
                    Some(drive)
                };
                from_drive().or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
            }).map(PathBuf::from)?;
            let xdg = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
            runtime_global_paths(&home, &xdg)
        }
        #[cfg(test)]
        GlobalSource::Discovery(origins) => runtime_global_paths(&origins.home, &origins.xdg),
    }
}

fn runtime_global_paths(home: &Path, xdg: &Path) -> Option<Vec<PathBuf>> {
    if !home.is_absolute() || !xdg.is_absolute() { return None; }
    // Git gives ~/.gitconfig higher precedence than the XDG config.
    Some(vec![xdg.join("git/config"), home.join(".gitconfig")])
}

fn discovery_origins(source: &GlobalSource) -> Option<&DiscoveryOrigins> {
    match source {
        #[cfg(test)]
        GlobalSource::Discovery(origins) => Some(origins),
        _ => None,
    }
}

fn uses_runtime_discovery(source: &GlobalSource) -> bool {
    match source {
        GlobalSource::Runtime => true,
        #[cfg(test)]
        GlobalSource::Discovery(_) => true,
        _ => false,
    }
}

fn runtime_system_attributes_path(dir: &Path, meta: &Path, objects: &Path) -> Option<String> {
    let (code, output) = run_inner(dir, meta, objects, &["var", "GIT_ATTR_SYSTEM"], None, false, None, true, None)?;
    (code == 0).then_some(output)
}

fn bounded_metadata_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if !path.is_absolute() || text.len() > 2048 || text.chars().any(char::is_control)
        || text.replace('\\', "/").starts_with("//") || path.components().count() > 64
        || path.components().any(|part| matches!(part, std::path::Component::ParentDir)) { return false; }
    #[cfg(windows)]
    {
        let bytes = text.as_bytes();
        if bytes.get(1) == Some(&b':') && crate::terminal::sys::is_remote_drive(bytes[0] as char) { return false; }
    }
    #[cfg(unix)]
    if crate::terminal::sys::is_remote_path(path) { return false; }
    true
}

/// Probe only whether a fixed Git metadata path exists; never read its body.
fn fixed_metadata_present(path: &Path) -> Option<bool> {
    if !bounded_metadata_path(path) { return None; }
    let parent = path.parent()?;
    let mut prefix = PathBuf::new();
    for component in parent.components() {
        prefix.push(component.as_os_str());
        if !prefix.has_root() { continue; }
        match std::fs::symlink_metadata(&prefix) {
            Ok(_) if plain(&prefix, true) => {},
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
            _ => return None,
        }
    }
    let _parents = super::pin_existing_path(parent)?;
    match std::fs::symlink_metadata(path) {
        Ok(_) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

fn global_layer(dir: &Path, meta: &Path, objects: &Path, path: &Path) -> Option<ConfigLayer> {
    if !bounded_metadata_path(path) { return None; }
    let parent = path.parent()?;
    let mut prefix = PathBuf::new();
    for component in parent.components() {
        prefix.push(component.as_os_str());
        if !prefix.has_root() { continue; }
        match std::fs::symlink_metadata(&prefix) {
            Ok(_) if plain(&prefix, true) => {},
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(ConfigLayer { absent: Some(path.to_path_buf()), ..Default::default() }),
            _ => return None,
        }
    }
    let _parents = super::pin_existing_path(parent)?;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(ConfigLayer { absent: Some(path.to_path_buf()), ..Default::default() }),
        Err(_) => return None,
        Ok(_) => {},
    }
    let mut config = BoundConfig::open(path)?;
    Some(ConfigLayer {
        autocrlf: scalar(dir, meta, objects, &mut config, "core.autocrlf")?,
        filemode: scalar(dir, meta, objects, &mut config, "core.filemode")?,
        eol: scalar(dir, meta, objects, &mut config, "core.eol")?,
        includes: config_has(dir, meta, objects, &mut config, r"^include(if)?\.")?,
        attributes: config_has(dir, meta, objects, &mut config, r"^core\.attributesfile$")?,
        excludes: config_has(dir, meta, objects, &mut config, r"^core\.excludesfile$")?,
        guard: Some(config),
        absent: None,
    })
}

/// Query only fixed system metadata, with implicit system loading still disabled.
/// The synthetic origin, when supplied, affects the child only; both paths use
/// the same explicit --system queries and the same layer/precedence logic.
fn system_layer(dir: &Path, meta: &Path, objects: &Path, source: &GlobalSource) -> Option<ConfigLayer> {
    let origins = discovery_origins(source);
    let scalar = |key: &str| {
        let (code, value) = run_inner(dir, meta, objects,
            &["config", "--system", "--no-includes", "--get", key], None, false, origins, false, None)?;
        match code { 0 => Some(Some(value.trim().to_ascii_lowercase())), 1 => Some(None), _ => None }
    };
    let has = |pattern: &str| {
        let (code, _) = run_inner(dir, meta, objects,
            &["config", "--system", "--no-includes", "--name-only", "--get-regexp", pattern], None, true, origins, false, None)?;
        match code { 0 => Some(true), 1 => Some(false), _ => None }
    };
    Some(ConfigLayer {
        autocrlf: scalar("core.autocrlf")?,
        filemode: scalar("core.filemode")?,
        eol: scalar("core.eol")?,
        includes: has(r"^include(if)?\.")?,
        attributes: has(r"^core\.attributesfile$")?,
        excludes: has(r"^core\.excludesfile$")?,
        guard: None,
        absent: None,
    })
}

/// A higher-precedence inaccessible scope makes the effective value unknown.
fn overlay(lower: Option<Option<String>>, higher: Option<Option<String>>) -> Option<Option<String>> {
    match higher { None => None, Some(Some(value)) => Some(Some(value)), Some(None) => lower }
}

/// Local > global > system > Git default; inaccessible lower levels matter only
/// when no higher-precedence value is present. Values are validated before use.
fn effective(local: Option<String>, global: Option<Option<String>>, system: Option<Option<String>>, default: &'static str) -> Option<String> {
    if let Some(value) = local { return Some(value); }
    if let Some(value) = global? { return Some(value); }
    if let Some(value) = system? { return Some(value); }
    Some(default.to_owned())
}

/// Test observers are hermetic unless given an explicit, task-owned public source.
#[cfg(test)]
pub(in crate::aether) fn observe_with_fixture_source(dir: &Path, fixture_source: Option<&TestSource>, runner: &dyn super::super::workspace::Runner) -> Option<Facts> {
    let allowed = |path: &Path| path.starts_with(std::env::temp_dir()) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir));
    let source = match fixture_source {
        Some(TestSource::File(path)) if allowed(path) => GlobalSource::Fixture(path.clone()),
        Some(TestSource::Discovery(origins)) if [&origins.home, &origins.xdg, &origins.system_config, &origins.system_attributes].into_iter().all(|path| allowed(path)) => GlobalSource::Discovery(origins.clone()),
        Some(_) => return None,
        None => GlobalSource::None,
    };
    observe_from(dir, source, Some(runner))
}

pub(in crate::aether) fn observe(dir: &Path) -> Option<Facts> {
    #[cfg(test)]
    let source = GlobalSource::None;
    #[cfg(not(test))]
    let source = GlobalSource::Runtime;
    #[cfg(test)]
    { observe_from(dir, source, None) }
    #[cfg(not(test))]
    { observe_from(dir, source) }
}

fn observe_from(dir: &Path, global_source: GlobalSource, #[cfg(test)] runner: Option<&dyn super::super::workspace::Runner>) -> Option<Facts> {
    let _objects_pin = super::pin_existing_path(&dir.join(".git/objects"))?;
    let (meta, objects) = isolated(dir)?;
    let source_config = dir.join(".git/config");
    if !plain(&source_config, false) { return None; }
    let mut config = BoundConfig::open(&source_config)?;
    // Instance-owned test runner barrier: the actual config handle is held here.
    #[cfg(test)]
    if dir.join(".git/AETHER_TEST_CONFIG_GATE").is_file() {
        if let Some(runner) = runner { let _ = runner.run("aether-test-config-gate", &[], dir); }
    }
    if !config.valid() { return None; }
    let paths = global_paths(&global_source);
    let layers: Vec<Option<ConfigLayer>> = match &paths {
        Some(paths) => paths.iter().map(|path| global_layer(dir, &meta.0, &objects, path)).collect(),
        None => vec![None],
    };
    // These implicit Git defaults are not config keys. Probe their fixed names
    // without reading their contents; a present/unavailable file makes coverage partial.
    let (default_attrs, default_excludes) = if uses_runtime_discovery(&global_source) {
        let base = paths.as_ref().and_then(|paths| paths.first()).and_then(|path| path.parent());
        match base {
            Some(base) => (fixed_metadata_present(&base.join("attributes")).unwrap_or(true), fixed_metadata_present(&base.join("ignore")).unwrap_or(true)),
            None => (true, true),
        }
    } else { (false, false) };
    let global_scalar = |select: fn(&ConfigLayer) -> &Option<String>| {
        layers.iter().fold(Some(None), |lower, layer| {
            overlay(lower, layer.as_ref().map(|value| select(value).clone()))
        })
    };
    let global_has = |select: fn(&ConfigLayer) -> bool| {
        if layers.iter().flatten().any(select) { Some(true) }
        else if layers.iter().any(Option::is_none) { None }
        else { Some(false) }
    };
    let system = if uses_runtime_discovery(&global_source) {
        system_layer(dir, &meta.0, &objects, &global_source)
    } else {
        Some(ConfigLayer::default())
    };
    let system_value = |select: fn(&ConfigLayer) -> &Option<String>| system.as_ref().map(|s| select(s).clone());
    let system_flag = |select: fn(&ConfigLayer) -> bool| system.as_ref().map(select);
    let autocrlf = effective(scalar(dir, &meta.0, &objects, &mut config, "core.autocrlf")?, global_scalar(|s| &s.autocrlf), system_value(|s| &s.autocrlf), "false");
    let filemode = effective(scalar(dir, &meta.0, &objects, &mut config, "core.filemode")?, global_scalar(|s| &s.filemode), system_value(|s| &s.filemode), "true");
    let eol = effective(scalar(dir, &meta.0, &objects, &mut config, "core.eol")?, global_scalar(|s| &s.eol), system_value(|s| &s.eol), "native");
    let includes_local = config_has(dir, &meta.0, &objects, &mut config, r"^include(if)?\.")?;
    let attrs_local = config_has(dir, &meta.0, &objects, &mut config, r"^core\.attributesfile$")?;
    let excludes_local = config_has(dir, &meta.0, &objects, &mut config, r"^core\.excludesfile$")?;
    let includes_global = global_has(|s| s.includes);
    let includes_system = system_flag(|s| s.includes);
    let attrs_global = global_has(|s| s.attributes);
    let attrs_system = system_flag(|s| s.attributes);
    let excludes_global = global_has(|s| s.excludes);
    let excludes_system = system_flag(|s| s.excludes);
    let includes = includes_local || includes_global.unwrap_or(true) || includes_system.unwrap_or(true);
    // Attribute contents remain disabled. Runtime uses Git's path-only query;
    // a synthetic origin is checked directly because Git does not honor an
    // environment override for its installed system-attributes location.
    let system_attrs = if let Some(origins) = discovery_origins(&global_source) {
        fixed_metadata_present(&origins.system_attributes).unwrap_or(true)
    } else if uses_runtime_discovery(&global_source) {
        match runtime_system_attributes_path(dir, &meta.0, &objects) {
            Some(path) if Path::new(path.trim()).is_absolute() => fixed_metadata_present(Path::new(path.trim())).unwrap_or(true),
            _ => true,
        }
    } else { false };
    let external_attrs = attrs_local || attrs_global.unwrap_or(true) || attrs_system.unwrap_or(true) || default_attrs || system_attrs;
    let external_excludes = excludes_local || excludes_global.unwrap_or(true) || excludes_system.unwrap_or(true) || default_excludes;
    let info_dir = dir.join(".git/info");
    let info_attrs = match std::fs::symlink_metadata(&info_dir) {
        Ok(_) if plain(&info_dir, true) => {
            let _info_pin = super::pin_existing_path(&info_dir)?;
            if !plain(&info_dir, true) { return None; }
            match std::fs::symlink_metadata(info_dir.join("attributes")) {
                Ok(_) => true, Err(e) if e.kind() == std::io::ErrorKind::NotFound => false, Err(_) => return None,
            }
        },
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    let info_excludes = match std::fs::symlink_metadata(&info_dir) {
        Ok(_) if plain(&info_dir, true) => {
            let _info_pin = super::pin_existing_path(&info_dir)?;
            if !plain(&info_dir, true) { return None; }
            let path = info_dir.join("exclude");
            match std::fs::symlink_metadata(&path) {
                Ok(_) => match read_limited(&path, 256 * 1024).and_then(|bytes| String::from_utf8(bytes).ok()) {
                    Some(text) => text.lines().any(|line| !line.is_empty() && !line.starts_with('#')),
                    None => true,
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => true,
            }
        },
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    };
    let mut reasons = Vec::new();
    if includes { reasons.push("configuration includes or inaccessible scope"); }
    if external_attrs || info_attrs { reasons.push("external or info attributes not inspected"); }
    if external_excludes || info_excludes { reasons.push("external or info excludes not inspected"); }
    let mut unknown_tracked = includes || external_attrs || info_attrs || autocrlf.is_none() || filemode.is_none();
    let unknown_untracked = includes || external_excludes || info_excludes;
    let auto = match autocrlf.as_deref() {
        Some("true" | "yes" | "on" | "1") => "true", Some("input") => "input",
        Some("false" | "no" | "off" | "0") | None => "false", _ => return None,
    };
    let mode = match filemode.as_deref() {
        Some("true" | "yes" | "on" | "1") => "true",
        Some("false" | "no" | "off" | "0") | None => "true", _ => return None,
    };
    let eol_unknown = eol.is_none();
    let eol = match eol.as_deref() { Some("lf") => "lf", Some("crlf") => "crlf", Some("native") | None => "native", _ => return None };
    if autocrlf.is_none() || filemode.is_none() || (auto != "true" && eol_unknown) {
        reasons.push("effective normalization settings unavailable");
        unknown_tracked = true;
    }
    let mut limited = unknown_tracked || unknown_untracked;
    // Only validated scalar values enter the isolated config, never executable source configuration.
    std::fs::write(meta.0.join("config"), format!("[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tfilemode = {mode}\n\tautocrlf = {auto}\n\teol = {eol}\n\tsafecrlf = false\n")).ok()?;
    let branch = successful(dir, &meta.0, &objects, &["rev-parse", "--abbrev-ref", "HEAD"], None)?;
    let commit = successful(dir, &meta.0, &objects, &["log", "-1", "--format=%h %s"], None)?;
    let status = successful(dir, &meta.0, &objects, &["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=normal", "--ignore-submodules=all"], None)?;
    let mut records = Vec::new();
    for line in status.split('\0').filter(|s| !s.is_empty()) {
        let bytes = line.as_bytes();
        if bytes.len() < 4 || bytes[2] != b' ' || !bytes[0].is_ascii() || !bytes[1].is_ascii() { return None; }
        if records.len() == 20 { limited = true; reasons.push("status path limit reached"); break; }
        let path = &line[3..];
        if path.split(['/', '\\']).any(|part| crate::assistant::lookups::secretish(part) || crate::assistant::lookups::secret_dir(part)) { limited = true; if !reasons.contains(&"secret-like paths omitted") { reasons.push("secret-like paths omitted"); } continue; }
        records.push((line[..2].to_owned(), path.to_owned()));
    }
    // Empty status is not proof of normalization coverage. Inspect the entire
    // isolated index, not only paths that status happened to report. Both Git
    // outputs retain the existing byte/time bounds; failure withholds the snapshot.
    let tracked = successful(dir, &meta.0, &objects, &["ls-files", "--cached", "-z"], None)?;
    if !tracked.is_empty() && !tracked.ends_with('\0') { return None; }
    let mut expected: std::collections::HashSet<&str> = tracked.split_terminator('\0').collect();
    if expected.contains("") { return None; }
    // Staged deletions may no longer be in the index, but still need the prior check.
    expected.extend(records.iter().filter(|(kind, _)| kind != "??").map(|(_, path)| path.as_str()));
    // NUL-delimited end-to-end: quoted display names cannot disguise paths.
    let mut input = Vec::new();
    for path in &expected { input.extend_from_slice(path.as_bytes()); input.push(0); }
    let mut filtered = std::collections::HashSet::new();
    if !input.is_empty() {
        let attrs = successful(dir, &meta.0, &objects, &["check-attr", "-z", "--stdin", "filter"], Some(input))?;
        if !attrs.ends_with('\0') { return None; }
        let fields: Vec<&str> = attrs.split_terminator('\0').collect();
        if fields.len() != expected.len() * 3 { return None; }
        let mut seen = std::collections::HashSet::new();
        for row in fields.chunks_exact(3) {
            if row[1] != "filter" || !expected.contains(row[0]) || !seen.insert(row[0]) { return None; }
            if !matches!(row[2], "unspecified" | "unset") {
                filtered.insert(row[0].to_owned());
                limited = true;
                if !reasons.contains(&"custom filter normalization not executed") { reasons.push("custom filter normalization not executed"); }
            }
        }
    }
    let mut changes = Vec::new();
    for (kind, path) in records {
        if (kind != "??" && (filtered.contains(&path) || unknown_tracked)) || (kind == "??" && unknown_untracked) {
            limited = true;
            continue;
        }
        changes.push(super::super::project_card::bounded(&format!("{kind} {path}"), 120));
    }
    if !config.valid() || layers.iter().flatten().any(|layer| {
        layer.guard.as_ref().is_some_and(|guard| !guard.valid())
            || layer.absent.as_ref().is_some_and(|path| fixed_metadata_present(path) != Some(false))
    }) { return None; }
    Some(Facts { branch: super::super::project_card::bounded(branch.trim(), 120), commit: super::super::project_card::bounded(commit.trim(), 160), changes, limited, reasons })
}

#[cfg(test)]
mod tests {
    use super::{effective, overlay};

    #[test]
    fn global_layers_preserve_order_and_unknown_higher_scope() {
        let value = |s: &str| Some(s.to_owned());
        assert_eq!(overlay(Some(value("xdg")), Some(value("home"))), Some(value("home")));
        assert_eq!(overlay(Some(value("xdg")), Some(None)), Some(value("xdg")));
        assert_eq!(overlay(Some(value("xdg")), None), None);
        assert_eq!(overlay(None, Some(value("home"))), Some(value("home")));
    }

    #[test]
    fn scalar_precedence_and_known_defaults_do_not_guess_through_unavailable_sources() {
        let value = |s: &str| Some(s.to_owned());
        assert_eq!(effective(value("local"), None, None, "default"), value("local"));
        assert_eq!(effective(None, Some(value("global")), None, "default"), value("global"));
        assert_eq!(effective(None, Some(None), Some(value("system")), "default"), value("system"));
        assert_eq!(effective(None, Some(None), Some(None), "default"), value("default"));
        assert_eq!(effective(None, None, Some(value("system")), "default"), None);
        assert_eq!(effective(None, Some(None), None, "default"), None);
    }
}
