mod common;

use aether_worktrees::semaphore::{self, DIR_ENV, HELD_ENV, SLOTS_ENV};
use common::Sandbox;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const BINARY: &str = env!("CARGO_BIN_EXE_aether-worktrees");
const TOOLS: [&str; 8] = ["cargo", "npm", "pnpm", "yarn", "bun", "go", "pytest", "dotnet"];

fn shim_path(dir: &Path, tool: &str) -> PathBuf {
    dir.join(format!("{tool}{}", env::consts::EXE_SUFFIX))
}

struct Fixture {
    sandbox: Sandbox,
    shims: PathBuf,
    other_shims: PathBuf,
    real: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let shims = aether_worktrees::shim::install(Path::new(BINARY), &sandbox.path("shim state")).unwrap();
        let other_shims = aether_worktrees::shim::install(Path::new(BINARY), &sandbox.path("other shim state")).unwrap();
        let real = sandbox.bin_dir();
        fs::write(
            real.join("fixture.js"),
            r#"
const args = process.argv.slice(2);
if (args[0] === 'build' && args[1] === 'kill-fixture') {
    require('node:fs').writeFileSync('payload-ready', String(process.pid));
    setTimeout(() => {}, 4000);
    return;
}
if (args[0] === 'build' && args[1] === 'daemon-fixture') {
    const daemon = require('node:child_process').spawn(process.execPath, [__filename, 'daemon-sleeper', process.cwd()], {
        detached: true, stdio: 'ignore', cwd: process.cwd(),
    });
    daemon.on('spawn', () => {
        daemon.unref();
        console.log(daemon.pid);
        process.exitCode = Number(args[2]);
    });
    return;
}
if (args[0] === 'daemon-sleeper') {
    const fs = require('node:fs');
    const path = require('node:path');
    const stop = path.join(args[1], 'stop-daemon');
    const stopped = path.join(args[1], 'daemon-stopped');
    fs.writeFileSync(path.join(args[1], 'daemon-ready'), String(process.pid));
    const deadline = Date.now() + 5000;
    const poll = setInterval(() => {
        if (fs.existsSync(stop)) {
            fs.writeFileSync(stopped, '');
            clearInterval(poll);
        } else if (Date.now() >= deadline) {
            clearInterval(poll);
        }
    }, 20);
    return;
}
if (args[0] === 'run' && args[1] === 'nested-fixture') {
    const { spawnSync } = require('node:child_process');
    const nested = spawnSync(process.platform === 'win32' ? 'npm.exe' : 'npm', ['test'], {
        stdio: 'inherit', timeout: 5000,
    });
    if (nested.error) throw nested.error;
    process.exit(nested.status ?? 1);
}
console.log(JSON.stringify([process.env.FIXTURE_TOOL, args, process.env.AETHER_BUILD_SEMAPHORE_HELD || null]));
process.exit(args[1] === 'successful-fixture' ? 0 : 23);
"#,
        )
        .unwrap();
        for tool in TOOLS {
            #[cfg(windows)]
            fs::write(
                real.join(format!("{tool}.cmd")),
                "@echo off\r\nset \"FIXTURE_TOOL=%~n0\"\r\nnode.exe \"%~dp0fixture.js\" %*\r\n",
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let path = real.join(tool);
                fs::write(
                    &path,
                    "#!/bin/sh\nFIXTURE_TOOL=${0##*/} exec node \"${0%/*}/fixture.js\" \"$@\"\n",
                )
                .unwrap();
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        Self { sandbox, shims, other_shims, real }
    }

    fn command(&self, tool: &str, args: &[&str]) -> Command {
        let path = env::join_paths(
            [self.shims.clone(), self.shims.join("../generation-0"), self.other_shims.clone(), self.real.clone()]
                .into_iter()
                .chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut cmd = Command::new(shim_path(&self.shims, tool));
        cmd.args(args)
            .current_dir(&self.sandbox.root)
            .env("PATH", path)
            .env(DIR_ENV, self.sandbox.path("semaphore"))
            .env(SLOTS_ENV, "1")
            .env_remove(HELD_ENV)
            .env_remove("AETHER_DISABLE_BUILD_SHIM");
        #[cfg(windows)]
        cmd.env("PATHEXT", ".COM;.EXE;.BAT;.CMD");
        cmd
    }

    fn holder(&self) -> semaphore::Guard {
        let mut opts = semaphore::Options::from_env("fixture owner");
        opts.dir = self.sandbox.path("semaphore");
        opts.slots = 1;
        opts.already_held = None;
        semaphore::acquire(&opts, &mut |_| {}).unwrap()
    }

    fn slot_value(&self) -> String {
        self.sandbox.path("semaphore").join("slot-0.lock").to_str().unwrap().to_owned()
    }

    fn assert_released_after_normal_exit(&self) {
        // Other Unix targets still exec, so the next contender reaps the dead owner.
        #[cfg(all(unix, not(target_os = "linux")))]
        drop(self.holder());
        assert!(!Path::new(&self.slot_value()).exists());
    }
}

fn check_marker(marker: &str) {
    let value: serde_json::Value = serde_json::from_str(marker).unwrap();
    assert_eq!(value["slot"], 0);
    assert!(value["lease"].as_str().is_some_and(|lease| !lease.is_empty() && lease.is_ascii()));
}

fn check_claimed(output: Output, tool: &str, args: &[&str], code: i32) {
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let marker = value[2].as_str().expect("heavy tool received a lease marker");
    check_marker(marker);
    check_exit(output, tool, args, Some(marker), code);
}

fn check(output: Output, tool: &str, args: &[&str], held: Option<&str>) {
    check_exit(output, tool, args, held, 23);
}

fn check_exit(output: Output, tool: &str, args: &[&str], held: Option<&str>, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().replace("\r\n", "\n"),
        format!("{}\n", serde_json::json!([tool, args, held])),
    );
}

#[test]
fn concurrent_installs_agree_and_upgrades_keep_old_paths_live() {
    let sandbox = Sandbox::new();
    let root = sandbox.path("private state");
    let barrier = std::sync::Barrier::new(4);
    let dirs = thread::scope(|scope| {
        let jobs: Vec<_> = (0..4).map(|_| scope.spawn(|| {
            barrier.wait();
            aether_worktrees::shim::install(Path::new(BINARY), &root).unwrap()
        })).collect();
        jobs.into_iter().map(|job| job.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(dirs.iter().all(|dir| dir == &dirs[0]));
    let old = &dirs[0];
    let replacement = sandbox.path("replacement");
    fs::write(&replacement, b"different companion build").unwrap();
    let new = aether_worktrees::shim::install(&replacement, &root).unwrap();
    assert_ne!(&new, old);
    for tool in TOOLS {
        assert_eq!(fs::read(shim_path(old, tool)).unwrap(), fs::read(BINARY).unwrap());
        assert_eq!(fs::read(shim_path(&new, tool)).unwrap(), b"different companion build");
    }
}

#[cfg(windows)]
#[test]
#[ignore = "diagnostic: requires the installed npm.cmd launcher"]
fn installed_npm_version_matches_cmd() {
    let f = Fixture::new();
    let path = env::var_os("PATH").unwrap();
    let npm_dir = env::split_paths(&path).find(|dir| dir.join("npm.cmd").is_file()).unwrap();
    let isolated_path = env::join_paths([&f.shims, &npm_dir].into_iter().cloned().chain(env::split_paths(&path))).unwrap();
    let tmp = f.sandbox.path("npm-cache");
    let configure = |command: &mut Command| {
        command.current_dir(&f.sandbox.root).env("npm_config_cache", &tmp)
            .env("npm_config_userconfig", f.sandbox.path("empty-npmrc"))
            .env("npm_config_globalconfig", f.sandbox.path("empty-global-npmrc"))
            .env("npm_config_offline", "true");
    };
    let mut direct = Command::new("cmd.exe");
    direct.args(["/d", "/c", "npm.cmd", "-v"]).env("PATH", &path);
    configure(&mut direct);
    let direct = direct.output().unwrap();
    let mut shim = f.command("npm", &["-v"]);
    shim.env("PATH", isolated_path);
    configure(&mut shim);
    let shim = shim.output().unwrap();
    eprintln!("direct: {direct:?}\nshim: {shim:?}");
    assert!(direct.status.success() && shim.status.success());
    assert_eq!(shim.stdout, direct.stdout);
    assert_eq!(shim.stderr, direct.stderr);
    assert!(shim.stderr.is_empty());
}

#[test]
fn shim_only_path_reports_missing_real_tool_without_recursing_or_claiming_a_slot() {
    let f = Fixture::new();
    let path = env::join_paths([&f.shims, &f.other_shims]).unwrap();
    let output = f.command("cargo", &["build"]).env("PATH", path).output().unwrap();
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().replace("\r\n", "\n"),
        "aether-worktrees: cargo: real executable not found on PATH\n",
    );
    assert!(!f.sandbox.path("semaphore").exists());
}

#[cfg(windows)]
#[test]
fn powershell_only_tool_receives_literal_arguments_and_preserves_policy() {
    let f = Fixture::new();
    let scripts = f.sandbox.path("PowerShell launchers");
    fs::create_dir(&scripts).unwrap();
    fs::write(f.other_shims.join("npm.ps1"), "exit 99\n").unwrap();
    fs::copy(BINARY, scripts.join("powershell.exe")).unwrap();
    fs::write(scripts.join("npm.ps1"), r#"
foreach ($arg in $args) { [Console]::WriteLine($arg) }
[Console]::WriteLine($env:AETHER_BUILD_SEMAPHORE_HELD)
[Console]::Error.WriteLine('script stderr')
exit 23
"#).unwrap();
    let path = env::join_paths([&f.shims, &f.other_shims, &scripts]).unwrap();
    let output = f.command("npm", &["build", "two words", "a&b|c;$(literal)<d>e^f!%PATH%"])
        .env("PATH", path).env("PATHEXT", ".EXE;.CMD").output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap().replace("\r\n", "\n");
    let stderr = String::from_utf8(output.stderr).unwrap().replace("\r\n", "\n");
    f.assert_released_after_normal_exit();
    if output.status.code() == Some(1) && stdout.is_empty()
        && stderr.contains("npm.ps1") && stderr.contains("PSSecurityException")
        && stderr.contains("FullyQualifiedErrorId") && stderr.contains("UnauthorizedAccess")
    {
        eprintln!("Skipping PowerShell script argument assertions: system execution policy denied the local fixture:\n{stderr}");
        return;
    }
    assert_eq!(output.status.code(), Some(23), "{stderr}");
    let marker = stdout.strip_prefix("build\ntwo words\na&b|c;$(literal)<d>e^f!%PATH%\n")
        .and_then(|rest| rest.strip_suffix('\n')).expect("arguments followed by a lease marker");
    check_marker(marker);
    assert!(!marker.contains('\n'));
    assert_eq!(stderr, "script stderr\n");
}

#[cfg(windows)]
#[test]
fn native_launcher_wins_over_earlier_powershell_script() {
    let f = Fixture::new();
    let scripts = f.sandbox.path("earlier scripts");
    fs::create_dir(&scripts).unwrap();
    fs::write(scripts.join("npm.ps1"), "exit 99\n").unwrap();
    let path = env::join_paths([&f.shims, &scripts, &f.real].into_iter().cloned()
        .chain(env::split_paths(&env::var_os("PATH").unwrap()))).unwrap();
    let args = ["-v"];
    check(f.command("npm", &args).env("PATH", path).env("PATHEXT", ".PS1;.CMD").output().unwrap(), "npm", &args, None);
    assert!(!f.sandbox.path("semaphore").exists());
}

#[test]
fn light_commands_delegate_without_acquiring() {
    let f = Fixture::new();
    for (tool, args) in [
        ("cargo", &["+stable", "fmt"][..]),
        ("npm", &["--version"][..]),
        ("npm", &["-v"][..]),
        ("pnpm", &["-v"][..]),
        ("yarn", &["-v"][..]),
        ("bun", &["-v"][..]),
        ("pnpm", &["-V"][..]),
        ("yarn", &["--help"][..]),
        ("bun", &["help"][..]),
        ("go", &["version"][..]),
        ("pytest", &["--version"][..]),
        ("dotnet", &["--info"][..]),
        ("npm", &["status"][..]),
    ] {
        check(f.command(tool, args).output().unwrap(), tool, args, None);
    }
    assert!(!f.sandbox.path("semaphore").exists());
}

#[test]
fn opted_out_and_nested_commands_preserve_the_outer_slot_and_arguments() {
    let f = Fixture::new();
    let holder = f.holder();
    let lock = holder.slot_path().unwrap();
    let original = fs::read(lock).unwrap();
    let args = ["run", "verify", "--", "two words", "a&b|c<d>e^f!"];
    check(
        f.command("npm", &args).env("AETHER_DISABLE_BUILD_SHIM", "1").output().unwrap(),
        "npm", &args, None,
    );
    check(
        f.command("npm", &args).env(HELD_ENV, holder.held_env_value()).output().unwrap(),
        "npm", &args, Some(holder.held_env_value()),
    );
    assert_eq!(fs::read(lock).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn ordinary_heavy_exit_preserves_detached_daemon_and_releases_slot() {
    use std::time::Instant;

    for (exit_arg, exit_code) in [("0", 0), ("23", 23)] {
        let f = Fixture::new();
        let stdout = f.sandbox.path("shim-stdout");
        let stderr = f.sandbox.path("shim-stderr");
        // Wait on the shim itself, not on pipe EOF: on Windows a descendant can
        // inherit a pipe handle via the intermediate batch launcher.
        let status = f.command("cargo", &["build", "daemon-fixture", exit_arg])
            .stdout(fs::File::create(&stdout).unwrap())
            .stderr(fs::File::create(&stderr).unwrap())
            .status().unwrap();
        // Always request cleanup before asserting. Only a surviving daemon can acknowledge it.
        fs::write(f.sandbox.path("stop-daemon"), []).unwrap();
        let output = fs::read_to_string(stdout).unwrap();
        let errors = fs::read_to_string(stderr).unwrap();
        let pid = output.trim().parse::<u32>()
            .unwrap_or_else(|_| panic!("payload did not report its daemon: {status}, {output:?}, {errors:?}"));
        let deadline = Instant::now() + Duration::from_secs(6);
        while semaphore::is_pid_alive(pid) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!semaphore::is_pid_alive(pid), "fixture daemon PID {pid} did not stop");
        assert_eq!(status.code(), Some(exit_code), "{errors}");
        assert_eq!(output.replace("\r\n", "\n"), format!("{pid}\n"));
        assert!(errors.is_empty(), "{errors}");
        assert!(
            f.sandbox.path("daemon-stopped").is_file(),
            "daemon PID {pid} did not acknowledge cleanup after exit {exit_code}; ready={:?}",
            fs::read_to_string(f.sandbox.path("daemon-ready")),
        );
        f.assert_released_after_normal_exit();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_normal_exit_removes_slot_without_another_claim() {
    for (fixture, code) in [("successful-fixture", 0), ("failing-fixture", 23)] {
        let f = Fixture::new();
        let args = ["build", fixture];
        let output = f.command("cargo", &args).output().unwrap();
        let slot = f.slot_value();
        check_claimed(output, "cargo", &args, code);
        assert!(!Path::new(&slot).exists(), "slot remains after payload exit {code}");
    }
}

#[test]
fn killing_a_heavy_shim_stops_its_payload_and_the_slot_can_be_reused() {
    use std::time::Instant;

    let f = Fixture::new();
    let mut child = f.command("cargo", &["build", "kill-fixture"])
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let ready = f.sandbox.path("payload-ready");
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        if let Some(pid) = fs::read_to_string(&ready).ok().and_then(|s| s.parse::<u32>().ok()) {
            break Some(pid);
        }
        if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let shim_pid = child.id();
    let recorded_owner = fs::read(&f.slot_value()).ok().and_then(|raw| {
        serde_json::from_slice::<serde_json::Value>(&raw).ok()?.get("pid")?.as_u64()
    });
    if child.try_wait().unwrap().is_none() {
        child.kill().unwrap();
    }
    // Reap the killed child first: on Unix kill(pid, 0) also succeeds for a zombie.
    // On Windows the observed payload PID is a separate descendant in the job.
    child.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(1);
    let survived = pid.is_some_and(|pid| {
        while payload_is_running(pid) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        payload_is_running(pid)
    });
    let output = child.wait_with_output().unwrap();
    let pid = pid.unwrap_or_else(|| panic!("payload did not start: {output:?}"));
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(recorded_owner, Some(u64::from(shim_pid)));
    assert!(!survived, "payload PID {pid} survived shim termination");
    #[cfg(all(unix, not(target_os = "linux")))]
    assert_eq!(pid, shim_pid);
    let next = f.holder();
    assert_eq!(next.slot_path(), Some(Path::new(&f.slot_value())));
    check_marker(next.held_env_value());
    drop(next);
    assert!(!Path::new(&f.slot_value()).exists());
}

fn payload_is_running(pid: u32) -> bool {
    // Linux can leave a killed orphan as a zombie until its adopter reaps it (including WSL).
    #[cfg(target_os = "linux")]
    if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
        if stat.rsplit_once(") ").is_some_and(|(_, fields)| fields.starts_with("Z ")) {
            return false;
        }
    }
    semaphore::is_pid_alive(pid)
}

#[test]
fn heavy_child_can_invoke_another_heavy_shim_by_name_on_path() {
    let f = Fixture::new();
    let output = f.command("cargo", &["run", "nested-fixture"]).output().unwrap();
    check_claimed(output, "npm", &["test"], 23);
    f.assert_released_after_normal_exit();
}

#[test]
fn heavy_command_waits_reports_holder_and_releases_slot_after_child_failure() {
    let f = Fixture::new();
    let holder = f.holder();
    let lock = holder.slot_path().unwrap().to_owned();
    let original = fs::read(&lock).unwrap();
    let args = ["test", "--", "--help"];
    let mut child = f.command("cargo", &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut stderr = BufReader::new(stderr);
        let mut line = String::new();
        stderr.read_line(&mut line).unwrap();
        tx.send(line).unwrap();
        let mut remaining = Vec::new();
        stderr.read_to_end(&mut remaining).unwrap();
        remaining
    });
    let waiting = rx.recv_timeout(Duration::from_secs(5));
    let lock_while_waiting = fs::read(&lock);
    if waiting.is_err() {
        let _ = child.kill();
    }
    drop(holder);
    let mut output = child.wait_with_output().unwrap();
    output.stderr = reader.join().unwrap();
    assert_eq!(waiting.unwrap().replace("\r\n", "\n"), format!(
        "aether-worktrees: cargo is waiting for build slot held by PID {}\n", std::process::id(),
    ));
    assert_eq!(lock_while_waiting.unwrap(), original);
    check_claimed(output, "cargo", &args, 23);
    f.assert_released_after_normal_exit();
}
