//! The console program: Windows PowerShell (Bash or Zsh on Linux) started with a small prelude, and the agent runs it reports.
//!
//! The prelude does two things. It makes Tab show a completion menu (PSReadLine), and it wraps the
//! agent commands (`claude`, `codex`, `opencode`, `agy`) so that starting and ending one is written to
//! the window title as `radar|start|<agent>|<folder>` / `radar|end|<agent>`. ConPTY forwards title
//! changes as `ESC ] 0 ; text BEL`, which the host reads from the output stream. Nothing in the user's
//! command line is interpreted by Radar: it only learns *that* an agent started, and where.
//!
//! On Linux the console is the user's own shell, taken from `$SHELL` when that is an absolute, executable `bash` or `zsh`
//! (anything else, or unset: `/bin/bash`, and `/bin/sh` without marks when there is no Bash). The wrappers are shell
//! functions that print the very same title marks (`ESC ] 0 ; radar|start|<agent>|<folder> BEL`, `radar|end|<agent>`), so the
//! host's detector has no Unix branch. They are loaded by startup files AETHER writes under the state folder (mode `0600` in
//! a `0700` folder, rewritten only when their content differs; no path or variable is interpolated into them):
//! - Bash starts as `bash --rcfile <folder>/bashrc -i`; that file first sources the user's `~/.bashrc`, then defines the wrappers.
//! - Zsh starts as `zsh -i` with `ZDOTDIR=<folder>/zsh`. Its `.zshenv` reads the user's `.zshenv` (from the user's own
//!   `ZDOTDIR`, remembered in `AETHER_USER_ZDOTDIR`) and its `.zshrc` gives `ZDOTDIR` back, reads the user's `.zshrc` and
//!   defines the wrappers.
//!
//! Both are interactive **non-login** shells, so the user's `.bash_profile`/`.profile` and `.zprofile`/`.zlogin` are not read:
//! a terminal emulator does the same, and sourcing them from here would run them twice for a user who starts the host from a
//! login session. `AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE=1` skips the user's own files, as it skips the PowerShell profile.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;
#[cfg(unix)]
use std::path::Path;

#[cfg(windows)]
use super::base64;

pub const PROGRAM_SHELL: &str = "shell";
/// The commands the prelude wraps. The same names are accepted back from the output stream.
pub const AGENT_COMMANDS: [&str; 4] = ["claude", "codex", "opencode", "agy"];
/// Runs kept per console (the oldest are dropped).
pub const MAX_RUNS: usize = 24;
const MAX_PENDING: usize = 2048;
const MAX_CWD: usize = 1024;
/// A Radar session id is opaque text; this only keeps junk out of the host state.
const MAX_SESSION_ID: usize = 200;

/// One agent started from a console. `session_id` is the Radar session once it could be matched uniquely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub agent: String,
    pub cwd: String,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub session_id: Option<String>,
}

impl AgentRun {
    pub fn running(&self) -> bool {
        self.ended_ms.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Start { agent: String, cwd: String },
    End { agent: String },
}

/// The window-title text the prelude writes, parsed. Anything else (an agent's own title) is not a marker.
fn parse_title(payload: &[u8]) -> Option<Marker> {
    let text = std::str::from_utf8(payload).ok()?;
    let text = text.strip_prefix("0;").or_else(|| text.strip_prefix("2;"))?;
    let mut parts = text.splitn(4, '|');
    if parts.next()? != "radar" {
        return None;
    }
    let kind = parts.next()?;
    let agent = parts.next()?;
    if !AGENT_COMMANDS.contains(&agent) {
        return None;
    }
    match kind {
        "start" => {
            let cwd = parts.next()?.trim();
            if cwd.is_empty() || cwd.len() > MAX_CWD || cwd.chars().any(char::is_control) {
                return None;
            }
            Some(Marker::Start { agent: agent.to_string(), cwd: cwd.to_string() })
        }
        "end" => Some(Marker::End { agent: agent.to_string() }),
        _ => None,
    }
}

/// Finds the markers in a chunk of terminal output. `carry` holds an unfinished title sequence from the
/// previous chunk (a title can be split across reads); it never grows past a small bound.
pub fn scan_markers(carry: &mut Vec<u8>, chunk: &[u8]) -> Vec<Marker> {
    carry.extend_from_slice(chunk);
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let Some(rel) = carry[pos..].windows(2).position(|w| w == [0x1b, b']']) else {
            // Keep a trailing lone ESC: the `]` may open the next chunk.
            let keep = usize::from(carry.last() == Some(&0x1b));
            carry.drain(..carry.len() - keep);
            return out;
        };
        let start = pos + rel;
        let body = start + 2;
        let end = carry[body..].iter().position(|&b| b == 0x07 || b == 0x1b);
        let Some(end) = end.map(|e| body + e) else {
            // Unterminated so far: wait for more, unless it is already too long to be a title.
            if carry.len() - start > MAX_PENDING {
                carry.clear();
            } else {
                carry.drain(..start);
            }
            return out;
        };
        let mut next = end + 1;
        if carry[end] == 0x1b {
            // ST is ESC \ : a lone trailing ESC may still get its backslash.
            if end + 1 >= carry.len() {
                carry.drain(..start);
                return out;
            }
            next = end + 2;
        }
        if let Some(marker) = parse_title(&carry[body..end]) {
            out.push(marker);
        }
        pos = next;
    }
}

/// Applies a marker to the console's runs.
pub fn apply_marker(runs: &mut Vec<AgentRun>, marker: Marker, now_ms: u64) {
    match marker {
        Marker::Start { agent, cwd } => {
            // A start while the same agent is still marked running means its end marker was lost: close it.
            for run in runs.iter_mut().filter(|r| r.running() && r.agent == agent) {
                run.ended_ms = Some(now_ms);
            }
            runs.push(AgentRun { run_id: Some(uuid::Uuid::new_v4().to_string()), agent, cwd, started_ms: now_ms, ended_ms: None, session_id: None });
            if runs.len() > MAX_RUNS {
                runs.remove(0);
            }
        }
        Marker::End { agent } => {
            if let Some(run) = runs.iter_mut().rev().find(|r| r.running() && r.agent == agent) {
                run.ended_ms = Some(now_ms);
            }
        }
    }
}

/// Links the newest running, not yet linked run to a Radar session id. `false` when there is none or the id is unusable.
pub fn link_run(runs: &mut [AgentRun], session_id: &str) -> bool {
    if session_id.is_empty() || session_id.len() > MAX_SESSION_ID || session_id.chars().any(char::is_control) {
        return false;
    }
    match runs.iter_mut().rev().find(|r| r.running() && r.session_id.is_none()) {
        Some(run) => {
            run.session_id = Some(session_id.to_string());
            true
        }
        None => false,
    }
}

/// The Radar session of the agent running in a console right now, if it was matched.
pub fn linked_session(runs: &[AgentRun]) -> Option<String> {
    runs.iter().rev().find(|r| r.running()).and_then(|r| r.session_id.clone())
}

#[cfg(windows)]
const PRELUDE: &str = r#"
try { Set-PSReadLineKeyHandler -Key Tab -Function MenuComplete -ErrorAction Stop } catch {}
try { Set-PSReadLineOption -PredictionSource History -ErrorAction Stop } catch {}
function global:Invoke-RadarAgent([string]$Name, [object[]]$ArgumentList) {
  $app = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
  if (-not $app) { Write-Host "${Name}: no se encontro en el PATH" -ForegroundColor Red; return }
  $Host.UI.RawUI.WindowTitle = "radar|start|$Name|$((Get-Location).ProviderPath)"
  try { & $app.Source @ArgumentList } finally { $Host.UI.RawUI.WindowTitle = "radar|end|$Name" }
}
foreach ($n in 'claude','codex','opencode','agy') {
  Set-Item -Path "function:global:$n" -Value ([scriptblock]::Create("Invoke-RadarAgent '$n' `$args"))
}
Clear-Host
"#;

/// `-EncodedCommand` takes base64 of UTF-16LE, which avoids every quoting problem on the command line.
#[cfg(windows)]
fn encoded_prelude() -> String {
    let bytes: Vec<u8> = PRELUDE.trim().encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    base64::encode(&bytes)
}

/// `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`: the one that ships with Windows.
#[cfg(windows)]
pub fn shell_exe(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let root = env("SystemRoot").filter(|s| !s.is_empty()).unwrap_or_else(|| "C:\\Windows".to_string());
    PathBuf::from(root).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe")
}

/// The fixed command line of the console: no user text reaches it.
#[cfg(windows)]
pub fn shell_argv(env: &dyn Fn(&str) -> Option<String>) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec![shell_exe(env).into(), "-NoLogo".into()];
    if env(super::ENV_SHELL_NO_PROFILE).as_deref() == Some("1") {
        argv.push("-NoProfile".into());
    }
    argv.extend(["-NoExit".into(), "-EncodedCommand".into(), encoded_prelude().into()]);
    argv
}

/// The variables the console starts with on top of the host's: none for PowerShell.
#[cfg(windows)]
pub fn shell_env(_env: &dyn Fn(&str) -> Option<String>) -> Vec<(OsString, OsString)> {
    Vec::new()
}

/// Writes what the console needs on disk before it starts: nothing for PowerShell, whose prelude is a command line.
#[cfg(windows)]
pub fn ensure_shell_files(_env: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
    Ok(())
}

/// Which shell the console starts and so what it gets.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Bash,
    Zsh,
    /// `/bin/sh` when there is no Bash: no startup file, no wrapper, no marks.
    Plain,
}

#[cfg(unix)]
impl Flavor {
    fn needs_files(self) -> bool {
        self != Flavor::Plain
    }

    /// The fixed command line: only paths AETHER chose reach it.
    fn argv(self, exe: &Path, shell_dir: &Path) -> Vec<OsString> {
        match self {
            Flavor::Bash => vec![exe.into(), "--rcfile".into(), shell_dir.join("bashrc").into(), "-i".into()],
            Flavor::Zsh | Flavor::Plain => vec![exe.into(), "-i".into()],
        }
    }

    /// Zsh finds its startup files through `ZDOTDIR`; the user's own is kept in `AETHER_USER_ZDOTDIR` (empty when unset).
    fn env(self, shell_dir: &Path, user_zdotdir: &str) -> Vec<(OsString, OsString)> {
        match self {
            Flavor::Zsh => vec![("ZDOTDIR".into(), shell_dir.join("zsh").into()), ("AETHER_USER_ZDOTDIR".into(), user_zdotdir.into())],
            Flavor::Bash | Flavor::Plain => Vec::new(),
        }
    }
}

/// `$SHELL` when it is an absolute, executable file called `bash` or `zsh`; else `system_bash` when that runs; else `sh`.
#[cfg(unix)]
fn choose(env: &dyn Fn(&str) -> Option<String>, system_bash: &Path, sh: &Path) -> (PathBuf, Flavor) {
    if let Some(shell) = env("SHELL").map(PathBuf::from).filter(|p| p.is_absolute() && super::protocol::is_runnable(p)) {
        match shell.file_name().and_then(|n| n.to_str()) {
            Some("bash") => return (shell, Flavor::Bash),
            Some("zsh") => return (shell, Flavor::Zsh),
            _ => {}
        }
    }
    if super::protocol::is_runnable(system_bash) { (system_bash.to_path_buf(), Flavor::Bash) } else { (sh.to_path_buf(), Flavor::Plain) }
}

#[cfg(unix)]
fn pick(env: &dyn Fn(&str) -> Option<String>) -> (PathBuf, Flavor) {
    choose(env, Path::new("/bin/bash"), Path::new("/bin/sh"))
}

/// Where the startup files go: `shell` under the host's base folder (`AGENT_RADAR_TERMINAL_DIR`, else the state folder).
#[cfg(unix)]
fn shell_dir(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    env(super::ENV_DIR).filter(|d| !d.is_empty()).map_or_else(super::base_dir, PathBuf::from).join("shell")
}

/// The shell the console starts (`$SHELL` when it is Bash or Zsh, else `/bin/bash`, else `/bin/sh`).
#[cfg(unix)]
pub fn shell_exe(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    pick(env).0
}

/// The fixed command line of the console: no user text reaches it.
#[cfg(unix)]
pub fn shell_argv(env: &dyn Fn(&str) -> Option<String>) -> Vec<OsString> {
    let (exe, flavor) = pick(env);
    flavor.argv(&exe, &shell_dir(env))
}

/// The variables the console starts with on top of the host's (`ZDOTDIR` for Zsh).
#[cfg(unix)]
pub fn shell_env(env: &dyn Fn(&str) -> Option<String>) -> Vec<(OsString, OsString)> {
    pick(env).1.env(&shell_dir(env), &env("ZDOTDIR").unwrap_or_default())
}

/// Installs a startup file when the shell would read one and the shell is not the plain `sh`. Called by the host before the
/// spawn; a failure refuses the launch, since the console would start without its wrappers.
#[cfg(unix)]
pub fn ensure_shell_files(env: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
    if !pick(env).1.needs_files() {
        return Ok(());
    }
    let dir = shell_dir(env);
    private_dir(&dir)?;
    private_dir(&dir.join("zsh"))?;
    write_private(&dir.join("bashrc"), &bash_rc())?;
    write_private(&dir.join("zsh").join(".zshenv"), &zsh_env())?;
    write_private(&dir.join("zsh").join(".zshrc"), &zsh_rc())
}

/// A real folder (never a link) that only the owner can enter.
#[cfg(unix)]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a real folder")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?,
        Err(e) => return Err(e),
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// `content` in `path` with mode `0600`, through a new file and a rename, and only when the file is not already exactly that.
#[cfg(unix)]
fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let current = std::fs::symlink_metadata(path).ok().is_some_and(|m| m.file_type().is_file() && m.permissions().mode() & 0o777 == 0o600)
        && std::fs::read_to_string(path).is_ok_and(|text| text == content);
    if current {
        return Ok(());
    }
    // Unique per call, not per process: launches racing in one host must never share a temporary file.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_file(&tmp);
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).and_then(|mut file| {
        file.write_all(content.as_bytes())?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&tmp, path)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// One function per agent: it prints the start mark, runs the real program (`command` skips the function itself) and prints the
/// end mark whatever the exit status, which it returns. `unalias` first, because an alias of the user's would turn the
/// definition into a syntax error. The agents are the ones the detector accepts (`AGENT_COMMANDS`).
#[cfg(unix)]
fn wrapper_functions() -> String {
    let mut text = String::from(
        r#"__aether_agent() {
  local agent="$1" rc=0
  shift
  if ! __aether_has "$agent"; then
    printf '%s: no se encontro en el PATH\n' "$agent" >&2
    return 127
  fi
  printf '\033]0;radar|start|%s|%s\007' "$agent" "$PWD"
  command "$agent" "$@"
  rc=$?
  printf '\033]0;radar|end|%s\007' "$agent"
  return "$rc"
}
"#,
    );
    text.push_str(&format!("unalias {} 2>/dev/null\n", AGENT_COMMANDS.join(" ")));
    for name in AGENT_COMMANDS {
        text.push_str(&format!("{name}() {{ __aether_agent {name} \"$@\"; }}\n"));
    }
    text
}

/// Whether `$1` is a program on the `PATH` (a function of the same name, ours, does not count).
#[cfg(unix)]
const BASH_HAS: &str = "__aether_has() { type -P \"$1\" >/dev/null 2>&1; }\n";
#[cfg(unix)]
const ZSH_HAS: &str = "__aether_has() { whence -p -- \"$1\" >/dev/null 2>&1 }\n";

#[cfg(unix)]
fn bash_wrappers() -> String {
    format!("{BASH_HAS}{}", wrapper_functions())
}

#[cfg(unix)]
fn zsh_wrappers() -> String {
    format!("{ZSH_HAS}{}", wrapper_functions())
}

/// Bash reads this instead of `~/.bashrc` (`--rcfile`).
#[cfg(unix)]
fn bash_rc() -> String {
    format!(
        r#"# AETHER console startup for Bash: read instead of ~/.bashrc (bash --rcfile), which it reads first.
# Written by AETHER and replaced when it differs: do not edit.
if [ "$AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE" != 1 ] && [ -r "$HOME/.bashrc" ]; then
  . "$HOME/.bashrc"
fi
{}"#,
        bash_wrappers()
    )
}

/// Zsh, step 1 of 2: ZDOTDIR is AETHER's folder, so Zsh reads this `.zshenv`, which runs the user's own from the user's own
/// ZDOTDIR (unset when it was), remembers where that ended up and points ZDOTDIR back here for the `.zshrc` that follows.
#[cfg(unix)]
fn zsh_env() -> String {
    String::from(
        r#"# AETHER console startup for Zsh, step 1 of 2: the user's own .zshenv.
# Written by AETHER and replaced when it differs: do not edit.
__aether_dir=$ZDOTDIR
if [[ -n $AETHER_USER_ZDOTDIR ]]; then ZDOTDIR=$AETHER_USER_ZDOTDIR; else unset ZDOTDIR; fi
if [[ $AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE != 1 && -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then
  . "${ZDOTDIR:-$HOME}/.zshenv"
fi
AETHER_USER_ZDOTDIR=$ZDOTDIR
ZDOTDIR=$__aether_dir
unset __aether_dir
"#,
    )
}

/// Zsh, step 2 of 2: gives the user's ZDOTDIR back (unset when it was), reads the user's `.zshrc` and defines the wrappers.
#[cfg(unix)]
fn zsh_rc() -> String {
    format!(
        r#"# AETHER console startup for Zsh, step 2 of 2: the user's own .zshrc, then the agent wrappers.
# Written by AETHER and replaced when it differs: do not edit.
__aether_user=${{AETHER_USER_ZDOTDIR:-$HOME}}
if [[ -n $AETHER_USER_ZDOTDIR ]]; then ZDOTDIR=$AETHER_USER_ZDOTDIR; else unset ZDOTDIR; fi
unset AETHER_USER_ZDOTDIR
if [[ $AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE != 1 && -r "$__aether_user/.zshrc" ]]; then
  . "$__aether_user/.zshrc"
fi
unset __aether_user
{}"#,
        zsh_wrappers()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(agent: &str, cwd: &str) -> Marker {
        Marker::Start { agent: agent.into(), cwd: cwd.into() }
    }

    #[test]
    fn titles_with_bel_or_st_are_read_and_other_titles_are_ignored() {
        let mut carry = Vec::new();
        let out = scan_markers(&mut carry, b"x\x1b]0;radar|start|claude|C:\\code\\p\x07mid\x1b]2;radar|end|claude\x1b\\y");
        assert_eq!(out, vec![start("claude", "C:\\code\\p"), Marker::End { agent: "claude".into() }]);
        assert!(carry.is_empty());
        assert!(scan_markers(&mut carry, b"\x1b]0;Claude Code\x07\x1b]0;radar|start|bash|C:\\x\x07\x1b]0;radar|start|codex|\x07").is_empty());
        assert!(scan_markers(&mut carry, b"\x1b]7;radar|start|claude|C:\\x\x07").is_empty(), "only title sequences count");
    }

    #[test]
    fn a_title_split_across_reads_is_still_found() {
        let whole: &[u8] = b"abc\x1b]0;radar|start|codex|C:\\work\x07tail";
        for cut in 1..whole.len() {
            let mut carry = Vec::new();
            let mut out = scan_markers(&mut carry, &whole[..cut]);
            out.extend(scan_markers(&mut carry, &whole[cut..]));
            assert_eq!(out, vec![start("codex", "C:\\work")], "cut at {cut}");
        }
    }

    #[test]
    fn pending_text_is_bounded() {
        let mut carry = Vec::new();
        let mut junk = b"\x1b]0;radar|start|claude|".to_vec();
        junk.extend(std::iter::repeat(b'a').take(MAX_PENDING * 2));
        scan_markers(&mut carry, &junk);
        assert!(carry.len() <= MAX_PENDING + 1, "{}", carry.len());
        scan_markers(&mut carry, b"\x1b");
        assert!(carry.len() <= 1);
    }

    #[test]
    fn runs_start_end_and_link_to_one_session() {
        let mut runs = Vec::new();
        apply_marker(&mut runs, start("claude", "C:\\a"), 10);
        assert_eq!(linked_session(&runs), None);
        assert!(link_run(&mut runs, "s1"));
        assert!(!link_run(&mut runs, "s2"), "a run links once");
        assert_eq!(linked_session(&runs).as_deref(), Some("s1"));
        apply_marker(&mut runs, Marker::End { agent: "codex".into() }, 15);
        assert_eq!(linked_session(&runs).as_deref(), Some("s1"), "another agent's end does not close it");
        apply_marker(&mut runs, Marker::End { agent: "claude".into() }, 20);
        assert_eq!(linked_session(&runs), None, "the link ends with the run");
        assert_eq!(runs[0].ended_ms, Some(20));
        assert!(!link_run(&mut runs, "s3"), "nothing running to link");
        apply_marker(&mut runs, start("codex", "C:\\b"), 30);
        assert!(!link_run(&mut runs, ""));
        assert!(!link_run(&mut runs, &"x".repeat(MAX_SESSION_ID + 1)));
        assert!(!link_run(&mut runs, "bad\nid"));
    }

    #[test]
    fn a_second_start_closes_a_run_whose_end_was_lost_and_runs_are_capped() {
        let mut runs = Vec::new();
        apply_marker(&mut runs, start("claude", "C:\\a"), 1);
        apply_marker(&mut runs, start("claude", "C:\\a"), 2);
        assert_eq!(runs.iter().filter(|r| r.running()).count(), 1);
        for i in 0..(MAX_RUNS as u64 * 2) {
            apply_marker(&mut runs, start("codex", "C:\\a"), 10 + i);
        }
        assert_eq!(runs.len(), MAX_RUNS);
    }

    #[cfg(unix)]
    mod unix {
        use super::super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::path::Path;

        fn scratch() -> PathBuf {
            let dir = std::env::temp_dir().join(format!("radar-console-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// An executable file called `name` under `dir` (the contents never run).
        fn program(dir: &Path, name: &str) -> PathBuf {
            let path = dir.join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        fn env_of(vars: &[(&str, String)]) -> impl Fn(&str) -> Option<String> {
            let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            move |k: &str| vars.iter().find(|(name, _)| name == k).map(|(_, v)| v.clone())
        }

        fn text(path: &Path) -> String {
            path.to_string_lossy().to_string()
        }

        #[test]
        fn bash_from_shell_starts_interactive_with_the_aether_rcfile_and_no_extra_environment() {
            let dir = scratch();
            let bash = program(&dir, "bash");
            let env = env_of(&[("SHELL", text(&bash)), (super::super::super::ENV_DIR, text(&dir.join("state")))]);
            assert_eq!(shell_exe(&env), bash);
            assert_eq!(shell_argv(&env), vec![OsString::from(&bash), "--rcfile".into(), dir.join("state").join("shell").join("bashrc").into(), "-i".into()]);
            assert!(shell_env(&env).is_empty());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn zsh_from_shell_starts_interactive_not_login_with_the_aether_zdotdir_and_remembers_the_users() {
            let dir = scratch();
            let zsh = program(&dir, "zsh");
            let zdotdir = dir.join("state").join("shell").join("zsh");
            let plain = env_of(&[("SHELL", text(&zsh)), (super::super::super::ENV_DIR, text(&dir.join("state")))]);
            assert_eq!(shell_exe(&plain), zsh);
            assert_eq!(shell_argv(&plain), vec![OsString::from(&zsh), "-i".into()], "interactive, and not a login shell (no -l)");
            assert_eq!(shell_env(&plain), vec![(OsString::from("ZDOTDIR"), zdotdir.clone().into()), ("AETHER_USER_ZDOTDIR".into(), OsString::new())]);
            let moved = env_of(&[("SHELL", text(&zsh)), ("ZDOTDIR", "/home/ana/.config/zsh".into()), (super::super::super::ENV_DIR, text(&dir.join("state")))]);
            assert_eq!(shell_env(&moved), vec![(OsString::from("ZDOTDIR"), zdotdir.into()), ("AETHER_USER_ZDOTDIR".into(), "/home/ana/.config/zsh".into())]);
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn any_other_shell_gets_the_system_bash_and_then_plain_sh_without_marks() {
            let dir = scratch();
            let fish = program(&dir, "fish");
            let not_exec = dir.join("sub");
            std::fs::create_dir_all(not_exec.join("bash")).unwrap(); // a folder called bash
            let relative = "bash".to_string();
            let missing = text(&dir.join("gone").join("bash"));
            let state = (super::super::super::ENV_DIR, text(&dir.join("state")));
            for shell in [None, Some(String::new()), Some(text(&fish)), Some(relative), Some(missing), Some(text(&not_exec.join("bash")))] {
                let env = env_of(&shell.iter().map(|s| ("SHELL", s.clone())).chain([state.clone()]).collect::<Vec<_>>());
                let system = Path::new("/bin/bash");
                assert_eq!(choose(&env, system, Path::new("/bin/sh")).0, system, "{shell:?}");
                assert_eq!(choose(&env, system, Path::new("/bin/sh")).1, Flavor::Bash, "{shell:?}");
                // Without a system bash it is `sh`, which gets no wrapper, no rcfile and no environment.
                let (exe, flavor) = choose(&env, &dir.join("no-bash"), Path::new("/bin/sh"));
                assert_eq!((exe, flavor), (PathBuf::from("/bin/sh"), Flavor::Plain), "{shell:?}");
            }
            // A bash that is not executable is not used either.
            let weak = dir.join("weak");
            std::fs::create_dir_all(&weak).unwrap();
            let bash = program(&weak, "bash");
            std::fs::set_permissions(&bash, std::fs::Permissions::from_mode(0o644)).unwrap();
            let env = env_of(&[("SHELL", text(&bash))]);
            assert_eq!(choose(&env, Path::new("/bin/bash"), Path::new("/bin/sh")).0, Path::new("/bin/bash"));
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn plain_sh_runs_interactive_with_no_environment_and_nothing_written() {
            let dir = scratch();
            let env = env_of(&[("SHELL", "/usr/bin/fish".into()), (super::super::super::ENV_DIR, text(&dir.join("state")))]);
            let (exe, flavor) = choose(&env, &dir.join("no-bash"), Path::new("/bin/sh"));
            assert_eq!((exe.as_path(), flavor), (Path::new("/bin/sh"), Flavor::Plain));
            assert_eq!(flavor.argv(&exe, &dir), vec![OsString::from("/bin/sh"), "-i".into()]);
            assert!(flavor.env(&dir, "").is_empty());
            assert!(!flavor.needs_files());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn the_startup_files_are_private_written_only_when_they_differ_and_never_through_a_link() {
            let dir = scratch();
            let bash = program(&dir, "bash");
            let env = env_of(&[("SHELL", text(&bash)), (super::super::super::ENV_DIR, text(&dir.join("state")))]);
            ensure_shell_files(&env).unwrap();
            let shell = dir.join("state").join("shell");
            let files = [shell.join("bashrc"), shell.join("zsh").join(".zshenv"), shell.join("zsh").join(".zshrc")];
            for folder in [&shell, &shell.join("zsh")] {
                assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700, "{folder:?}");
            }
            for file in &files {
                assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "{file:?}");
            }
            assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), bash_rc());
            assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), zsh_env());
            assert_eq!(std::fs::read_to_string(&files[2]).unwrap(), zsh_rc());
            // Same content and mode: nothing is rewritten (a rewrite goes through a new file, so the inode would change).
            let inodes: Vec<u64> = files.iter().map(|f| std::fs::metadata(f).unwrap().ino()).collect();
            ensure_shell_files(&env).unwrap();
            assert_eq!(inodes, files.iter().map(|f| std::fs::metadata(f).unwrap().ino()).collect::<Vec<_>>());
            // Changed content or a looser mode is put back.
            std::fs::write(&files[0], "echo tampered\n").unwrap();
            std::fs::set_permissions(&files[2], std::fs::Permissions::from_mode(0o644)).unwrap();
            ensure_shell_files(&env).unwrap();
            assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), bash_rc());
            assert_eq!(std::fs::metadata(&files[2]).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::read_dir(&shell).unwrap().count(), 2, "no temporary file is left behind");
            // A folder that is a link to somewhere else is refused, and nothing is written through it.
            let elsewhere = dir.join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            let other = dir.join("other-state");
            std::fs::create_dir_all(&other).unwrap();
            std::os::unix::fs::symlink(&elsewhere, other.join("shell")).unwrap();
            let linked = env_of(&[("SHELL", text(&bash)), (super::super::super::ENV_DIR, text(&other))]);
            assert!(ensure_shell_files(&linked).is_err());
            assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn launches_racing_in_one_host_all_succeed_and_leave_complete_private_files() {
            let dir = scratch();
            let bash = program(&dir, "bash");
            for round in 0..6 {
                let env = env_of(&[("SHELL", text(&bash)), (super::super::super::ENV_DIR, text(&dir.join(format!("state-{round}"))))]);
                let start = std::sync::Barrier::new(12);
                let results: Vec<std::io::Result<()>> = std::thread::scope(|scope| {
                    let workers: Vec<_> = (0..12).map(|_| scope.spawn(|| { start.wait(); (0..10).try_for_each(|_| ensure_shell_files(&env)) })).collect();
                    workers.into_iter().map(|w| w.join().unwrap()).collect()
                });
                assert!(results.iter().all(Result::is_ok), "round {round}: {results:?}");
                let shell = dir.join(format!("state-{round}")).join("shell");
                let expected = [(shell.join("bashrc"), bash_rc()), (shell.join("zsh").join(".zshenv"), zsh_env()), (shell.join("zsh").join(".zshrc"), zsh_rc())];
                for (file, content) in &expected {
                    assert_eq!(&std::fs::read_to_string(file).unwrap(), content, "{file:?}");
                    assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "{file:?}");
                }
                for folder in [&shell, &shell.join("zsh")] {
                    assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700, "{folder:?}");
                }
                assert_eq!(std::fs::read_dir(&shell).unwrap().count(), 2, "no temporary file is left behind");
                assert_eq!(std::fs::read_dir(shell.join("zsh")).unwrap().count(), 2, "no temporary file is left behind");
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn zsh_needs_the_files_too_and_the_files_do_not_depend_on_the_environment() {
            let dir = scratch();
            let zsh = program(&dir, "zsh");
            for state in ["radar-state-7f3", "it's a $HOME \"dir\""] {
                let env = env_of(&[("SHELL", text(&zsh)), (super::super::super::ENV_DIR, text(&dir.join(state)))]);
                ensure_shell_files(&env).unwrap();
                let shell = dir.join(state).join("shell");
                assert_eq!(std::fs::read_to_string(shell.join("zsh").join(".zshenv")).unwrap(), zsh_env());
                assert_eq!(std::fs::read_to_string(shell.join("zsh").join(".zshrc")).unwrap(), zsh_rc());
                assert!(!zsh_rc().contains(state) && !zsh_env().contains(state) && !bash_rc().contains(state), "no path is interpolated into shell code");
            }
            // `sh` needs none: nothing is created.
            let sh = env_of(&[("SHELL", "/usr/bin/fish".into()), (super::super::super::ENV_DIR, text(&dir.join("untouched")))]);
            if choose(&sh, Path::new("/nonexistent/bash"), Path::new("/bin/sh")).1 == Flavor::Plain {
                assert!(!dir.join("untouched").exists());
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn the_wrapper_text_is_pinned_and_covers_exactly_the_agents_the_detector_knows() {
            for rc in [bash_rc(), zsh_rc()] {
                assert!(rc.contains("printf '\\033]0;radar|start|%s|%s\\007' \"$agent\" \"$PWD\"\n"), "{rc}");
                assert!(rc.contains("printf '\\033]0;radar|end|%s\\007' \"$agent\"\n"), "{rc}");
                assert!(rc.contains("  command \"$agent\" \"$@\"\n  rc=$?\n"), "the real program runs by `command`, and its status is kept");
                assert!(rc.contains("  return \"$rc\"\n"));
                assert!(rc.contains("unalias claude codex opencode agy 2>/dev/null\n"), "an alias would break the definitions");
                for name in AGENT_COMMANDS {
                    assert!(rc.contains(&format!("{name}() {{ __aether_agent {name} \"$@\"; }}\n")), "{name} is wrapped");
                }
                assert_eq!(rc.matches("() { __aether_agent ").count(), AGENT_COMMANDS.len(), "exactly the agents of the PowerShell prelude");
            }
            assert!(bash_rc().contains("__aether_has() { type -P \"$1\" >/dev/null 2>&1; }\n"));
            assert!(zsh_rc().contains("__aether_has() { whence -p -- \"$1\" >/dev/null 2>&1 }\n"));
            // The rc files take the user's own files unless the test switch says otherwise.
            assert!(super::super::super::ENV_SHELL_NO_PROFILE == "AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE");
            assert!(bash_rc().starts_with("# AETHER console startup for Bash"));
            assert!(bash_rc().contains("if [ \"$AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE\" != 1 ] && [ -r \"$HOME/.bashrc\" ]; then\n  . \"$HOME/.bashrc\"\nfi\n"));
            assert!(zsh_env().contains("if [[ $AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE != 1 && -r \"${ZDOTDIR:-$HOME}/.zshenv\" ]]; then\n"));
            assert!(zsh_rc().contains("if [[ $AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE != 1 && -r \"$__aether_user/.zshrc\" ]]; then\n"));
        }

        /// Runs `shell` (when installed) over the wrappers with a fixed PATH and returns what it wrote to stdout and stderr.
        fn run_wrappers(shell: &str, wrappers: &str, script: &str, dir: &Path, agent_exit: i32) -> Option<(Vec<u8>, String, i32)> {
            let shell_path = ["/bin", "/usr/bin"].iter().map(|d| Path::new(d).join(shell)).find(|p| p.is_file())?;
            let bin = dir.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let claude = bin.join("claude");
            std::fs::write(&claude, format!("#!/bin/sh\nexit {agent_exit}\n")).unwrap();
            std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
            let file = dir.join("wrappers.sh");
            std::fs::write(&file, wrappers).unwrap();
            let out = std::process::Command::new(shell_path)
                .args(["-c", &format!(". '{}'\n{script}", file.display())])
                .current_dir(dir)
                .env_clear()
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("HOME", dir)
                .output()
                .unwrap();
            Some((out.stdout, String::from_utf8_lossy(&out.stderr).to_string(), out.status.code().unwrap_or(-1)))
        }

        #[test]
        fn the_wrappers_print_the_marks_the_detector_reads_keep_the_status_and_ignore_a_missing_agent() {
            for (shell, wrappers) in [("bash", bash_wrappers()), ("zsh", zsh_wrappers())] {
                let dir = scratch().canonicalize().unwrap();
                let Some((out, err, code)) = run_wrappers(shell, &wrappers, "claude --one 'two words'; echo \"status=$?\"; opencode; echo \"missing=$?\"", &dir, 3) else {
                    eprintln!("{shell} is not installed here: its wrappers were not run");
                    std::fs::remove_dir_all(&dir).unwrap();
                    continue;
                };
                let cwd = dir.to_string_lossy().to_string();
                let want = format!("\x1b]0;radar|start|claude|{cwd}\x07\x1b]0;radar|end|claude\x07status=3\nmissing=127\n");
                assert_eq!(String::from_utf8_lossy(&out), want, "{shell}: stderr {err:?}");
                assert_eq!(err, "opencode: no se encontro en el PATH\n", "{shell}");
                assert_eq!(code, 0, "{shell}");
                let mut carry = Vec::new();
                assert_eq!(scan_markers(&mut carry, &out), vec![Marker::Start { agent: "claude".into(), cwd }, Marker::End { agent: "claude".into() }], "{shell}");
                std::fs::remove_dir_all(&dir).unwrap();
            }
        }

        #[test]
        fn an_alias_of_the_user_does_not_break_the_wrappers() {
            for (shell, wrappers) in [("bash", bash_wrappers()), ("zsh", zsh_wrappers())] {
                let dir = scratch().canonicalize().unwrap();
                // Bash expands aliases in a `-c` script only with the option on; Zsh always does.
                let prelude = if shell == "bash" { "shopt -s expand_aliases\n" } else { "" };
                let Some((out, err, _)) = run_wrappers(shell, &format!("{prelude}alias claude='echo aliased'\n{wrappers}"), "claude", &dir, 0) else {
                    std::fs::remove_dir_all(&dir).unwrap();
                    continue;
                };
                assert!(String::from_utf8_lossy(&out).contains("radar|start|claude|"), "{shell}: {err:?} {:?}", String::from_utf8_lossy(&out));
                std::fs::remove_dir_all(&dir).unwrap();
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_command_line_is_fixed_and_the_prelude_round_trips() {
        let env = |k: &str| (k == "SystemRoot").then(|| "C:\\Windows".to_string());
        let argv = shell_argv(&env);
        assert_eq!(argv[0], OsString::from("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"));
        assert_eq!(argv[1..4], [OsString::from("-NoLogo"), OsString::from("-NoExit"), OsString::from("-EncodedCommand")]);
        let bare = |k: &str| (k == super::super::ENV_SHELL_NO_PROFILE).then(|| "1".to_string());
        assert!(shell_argv(&bare).contains(&OsString::from("-NoProfile")), "tests can turn the profile off");
        let decoded = base64::decode(argv[4].to_str().unwrap()).unwrap();
        let units: Vec<u16> = decoded.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = String::from_utf16(&units).unwrap();
        for name in AGENT_COMMANDS {
            assert!(text.contains(&format!("'{name}'")), "{name} is wrapped");
        }
        assert!(text.contains("MenuComplete") && text.contains("radar|start|"));
    }
}
