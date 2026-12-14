//! PATH shims backed by the machine-wide build semaphore.
//!
//! Install aliases with [`install`] and prepend the returned directory to the agent's `PATH`.
//! Light commands delegate without taking a slot. Other commands use the same semaphore as
//! `aether-worktrees verify`, including its nested-call bypass. Setting
//! `AETHER_DISABLE_BUILD_SHIM=1` disables slot acquisition even if the aliases are still on `PATH`.
//!
//! Windows prefers native `.com`/`.exe` and CMD `.bat`/`.cmd` launchers in `PATH` and
//! `PATHEXT` order. If none match, it runs the first eligible `.ps1` on `PATH` with
//! system Windows PowerShell `-File`, without changing execution policy.
//!
//! An owning Windows shim joins a kill-on-close job before spawning. Premature termination stops
//! job descendants; once the payload returns an exit status, the shim disarms the job to preserve
//! daemons such as sccache. On Linux the shim holds the slot until the payload exits and
//! arms a parent-death signal for the direct child. On other Unix targets the shim instead
//! replaces itself with the payload, and the next contender reaps its dead PID even after a
//! normal exit. Unix descendants of the direct payload are not tracked.
use crate::semaphore::{self, WaitEvent};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::atomic::{AtomicUsize, Ordering},
};

#[cfg(windows)]
mod windows_job;

const TOOLS: [&str; 8] = ["cargo", "npm", "pnpm", "yarn", "bun", "go", "pytest", "dotnet"];
const MARKER: &str = ".aether-build-shims";
static NEXT_STAGE: AtomicUsize = AtomicUsize::new(0);

/// Copies a trusted companion binary into an immutable generation beneath the caller's
/// private state root. Prepend the returned directory to PATH. Concurrent callers with
/// the same binary reuse a generation; changed bytes get a new one so that running
/// processes and existing PATHs remain valid (including on Windows).
pub fn install(binary: &Path, root: &Path) -> io::Result<PathBuf> {
    let base = std::path::absolute(root)?.join("build-shims");
    fs::create_dir_all(&base)?;
    let bytes = fs::read(binary)?;
    let mut stage = None;
    for index in 0usize.. {
        let generation = base.join(format!("generation-{index}"));
        match fs::read(generation.join(executable_name(TOOLS[0]))) {
            Ok(existing) if existing == bytes => return Ok(generation),
            Ok(_) => continue,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if stage.is_none() {
            stage = Some(stage_install(&base, binary, &bytes)?);
        }
        let staged = stage.as_ref().unwrap();
        match fs::rename(&staged.0, &generation) {
            Ok(()) => return Ok(generation),
            // A concurrent installer published here while we were staging. Check
            // this same generation again before trying the next index.
            Err(_) if generation.is_dir() => {
                if fs::read(generation.join(executable_name(TOOLS[0])))? == bytes {
                    return Ok(generation);
                }
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

struct Stage(PathBuf);

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stage_install(base: &Path, binary: &Path, bytes: &[u8]) -> io::Result<Stage> {
    let stage = loop {
        let path = base.join(format!(".stage-{}-{}", std::process::id(), NEXT_STAGE.fetch_add(1, Ordering::Relaxed)));
        match fs::create_dir(&path) {
            Ok(()) => break Stage(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let first = stage.0.join(executable_name(TOOLS[0]));
    fs::write(&first, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(binary)?.permissions().mode() & 0o777;
        fs::set_permissions(&first, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = binary;
    for tool in &TOOLS[1..] {
        let alias = stage.0.join(executable_name(tool));
        if fs::hard_link(&first, &alias).is_err() {
            fs::copy(&first, alias)?;
        }
    }
    fs::write(stage.0.join(MARKER), [])?;
    Ok(stage)
}

fn executable_name(tool: &str) -> String {
    format!("{tool}{}", env::consts::EXE_SUFFIX)
}

/// Dispatches a shim invocation by executable basename; returns `None` for the regular CLI.
#[doc(hidden)]
pub fn dispatch(executable: &OsStr, args: &[OsString]) -> Option<i32> {
    let name = Path::new(executable).file_name()?.to_str()?;
    #[cfg(windows)]
    let normalized = name.to_ascii_lowercase();
    #[cfg(windows)]
    let name = normalized.strip_suffix(".exe").unwrap_or(&normalized);
    let tool = TOOLS.into_iter().find(|&tool| tool == name)?;
    Some(run(tool, args))
}

fn run(tool: &str, args: &[OsString]) -> i32 {
    let target = match resolve(tool) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("aether-worktrees: {tool}: {error}");
            return 127;
        }
    };
    #[cfg(windows)]
    let mut command = match windows_command(&target) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("aether-worktrees: {tool}: {error}");
            return 126;
        }
    };
    #[cfg(not(windows))]
    let mut command = Command::new(target);
    // Rust handles native Windows argument encoding and checked batch-file escaping.
    // Do not assemble a shell command or use raw_arg here.
    command.args(args);
    let guard = if env::var_os("AETHER_DISABLE_BUILD_SHIM").as_deref() == Some(OsStr::new("1"))
        || is_light(tool, args)
    {
        None
    } else {
        if tool == "cargo" {
            crate::test_threads::apply(&mut command, args);
        }
        let options = semaphore::Options::from_env(tool);
        match semaphore::coordinator::heavy(&options, &env::current_dir().unwrap_or_default(), &mut |event| {
            if let WaitEvent::Waiting { holder_pid, .. } = event {
                match holder_pid {
                    Some(pid) => eprintln!("aether-worktrees: {tool} is waiting for build slot held by PID {pid}"),
                    None => eprintln!("aether-worktrees: {tool} is waiting for a build slot (holder PID unknown)"),
                }
            }
        }) {
            Ok(guard) => {
                command.env(semaphore::HELD_ENV, guard.held_env_value());
                Some(guard)
            }
            Err(error) => {
                eprintln!("aether-worktrees: {tool}: could not acquire build slot: {error}");
                return 1;
            }
        }
    };
    #[cfg(any(unix, windows))]
    let owns_slot = guard.as_ref().is_some_and(|guard| !guard.is_reentrant());
    #[cfg(target_os = "linux")]
    if owns_slot {
        arm_parent_death_signal(&mut command);
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    if owns_slot {
        use std::os::unix::process::CommandExt;
        // Success never returns: the PID in the slot now belongs to the payload.
        // On exec failure the original guard still releases the slot on return.
        let error = command.exec();
        eprintln!("aether-worktrees: {tool}: {error}");
        return 126;
    }
    #[cfg(windows)]
    let job = if owns_slot {
        match windows_job::join() {
            Ok(job) => Some(job),
            Err(error) => {
                eprintln!("aether-worktrees: {tool}: could not contain build process: {error}");
                return 1;
            }
        }
    } else {
        None
    };
    let result = command.status();
    #[cfg(windows)]
    if let Some(job) = job {
        // A reported exit status, including nonzero, ends admission for this
        // invocation without shutting down daemons started by the payload.
        match &result {
            Ok(_) => {
                if let Err(error) = job.disarm() {
                    eprintln!("aether-worktrees: {tool}: could not disarm build job: {error}");
                    std::mem::forget(guard);
                    return 1;
                }
            }
            Err(error) => {
                // No exit status: keep the slot until the armed job closes on exit.
                eprintln!("aether-worktrees: {tool}: {error}");
                std::mem::forget(guard);
                return 126;
            }
        }
    }
    drop(guard);
    match result {
        Ok(status) => exit_code(status),
        Err(error) => {
            eprintln!("aether-worktrees: {tool}: {error}");
            126
        }
    }
}

#[cfg(target_os = "linux")]
fn arm_parent_death_signal(command: &mut Command) {
    use std::{
        ffi::{c_int, c_ulong},
        os::unix::process::CommandExt,
    };

    const PR_SET_PDEATHSIG: c_int = 1;
    const SIGKILL: c_ulong = 9;
    extern "C" {
        fn prctl(option: c_int, ...) -> c_int;
        fn getppid() -> c_int;
    }

    let parent = std::process::id() as c_int;
    // SAFETY: the hook only calls fork-safe Linux interfaces and constructs OS errors;
    // it does not allocate or acquire locks between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if prctl(PR_SET_PDEATHSIG, SIGKILL, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) == -1 {
                return Err(io::Error::last_os_error());
            }
            // If the parent died before prctl armed the signal, abort before exec.
            if getppid() != parent {
                return Err(ErrorKind::BrokenPipe.into());
            }
            Ok(())
        });
    }
}

fn is_light(tool: &str, args: &[OsString]) -> bool {
    let args = if tool == "cargo" && args.first().is_some_and(|arg| arg.to_string_lossy().starts_with('+')) {
        &args[1..]
    } else {
        args
    };
    for arg in args {
        match (tool, arg.to_str()) {
            (_, Some("--version" | "-V" | "--help" | "-h")) => return true,
            ("npm" | "pnpm" | "yarn" | "bun", Some("-v")) => return true,
            ("cargo", Some("-q" | "--quiet" | "-v" | "-vv" | "--verbose" | "--locked" | "--offline" | "--frozen")) => continue,
            ("dotnet", Some("--info" | "--list-sdks" | "--list-runtimes")) => return true,
            ("go", Some("version" | "env")) => return true,
            ("pytest", _) => return false, // Positional arguments are test selectors.
            (_, Some("help" | "fmt" | "status")) => return true,
            _ => return false,
        }
    }
    false
}

fn resolve(tool: &str) -> io::Result<PathBuf> {
    let own_dir = fs::canonicalize(env::current_exe()?)?.parent().map(Path::to_owned);
    let names = search_names(tool);
    #[cfg(windows)]
    let script_name = format!("{tool}.ps1");
    #[cfg(windows)]
    let mut script = None;
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            let dir = if dir.as_os_str().is_empty() { env::current_dir()? } else { std::path::absolute(dir)? };
            if dir.join(MARKER).is_file() || (own_dir.is_some() && fs::canonicalize(&dir).ok() == own_dir) {
                continue;
            }
            for name in &names {
                let candidate = dir.join(name);
                if is_real_launcher(&candidate, own_dir.as_deref()) {
                    return Ok(candidate);
                }
            }
            #[cfg(windows)]
            if script.is_none() {
                let candidate = dir.join(&script_name);
                if is_real_launcher(&candidate, own_dir.as_deref()) {
                    script = Some(candidate);
                }
            }
        }
    }
    #[cfg(windows)]
    if let Some(script) = script {
        return Ok(script);
    }
    Err(io::Error::new(ErrorKind::NotFound, "real executable not found on PATH"))
}

fn is_real_launcher(candidate: &Path, own_dir: Option<&Path>) -> bool {
    // Directory aliases and links into other shim generations must not recurse.
    // Only canonicalize for this check: Rustup proxies need the original `cargo` name.
    is_executable(candidate)
        && !fs::canonicalize(candidate).ok().is_some_and(|target| {
            target.parent().is_some_and(|parent| {
                Some(parent) == own_dir || parent.join(MARKER).is_file()
            })
        })
}

#[cfg(windows)]
fn windows_command(target: &Path) -> io::Result<Command> {
    use std::os::windows::ffi::OsStringExt;

    if !target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ps1")) {
        return Ok(Command::new(target));
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }

    let mut buffer = vec![0; 260];
    let system_dir = loop {
        // SAFETY: buffer holds `len` writable UTF-16 code units.
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < buffer.len() {
            break PathBuf::from(OsString::from_wide(&buffer[..len]));
        }
        buffer.resize(len + 1, 0);
    };
    let mut command = Command::new(system_dir.join(r"WindowsPowerShell\v1.0\powershell.exe"));
    command.args(["-NoProfile", "-NonInteractive", "-File"]).arg(target);
    Ok(command)
}

#[cfg(windows)]
fn search_names(tool: &str) -> Vec<String> {
    let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    extensions.split(';').filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), ".com" | ".exe" | ".bat" | ".cmd"))
        .map(|ext| format!("{tool}{ext}")).collect()
}

#[cfg(not(windows))]
fn search_names(tool: &str) -> Vec<String> {
    vec![tool.to_owned()]
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}
