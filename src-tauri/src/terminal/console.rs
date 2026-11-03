//! The console program: Windows PowerShell started with a small prelude, and the agent runs it reports.
//!
//! The prelude does two things. It makes Tab show a completion menu (PSReadLine), and it wraps the
//! agent commands (`claude`, `codex`, `opencode`, `agy`) so that starting and ending one is written to
//! the window title as `radar|start|<agent>|<folder>` / `radar|end|<agent>`. ConPTY forwards title
//! changes as `ESC ] 0 ; text BEL`, which the host reads from the output stream. Nothing in the user's
//! command line is interpreted by Radar: it only learns *that* an agent started, and where.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;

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
fn encoded_prelude() -> String {
    let bytes: Vec<u8> = PRELUDE.trim().encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    base64::encode(&bytes)
}

/// `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`: the one that ships with Windows.
pub fn shell_exe(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let root = env("SystemRoot").filter(|s| !s.is_empty()).unwrap_or_else(|| "C:\\Windows".to_string());
    PathBuf::from(root).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe")
}

/// The fixed command line of the console: no user text reaches it.
pub fn shell_argv(env: &dyn Fn(&str) -> Option<String>) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec![shell_exe(env).into(), "-NoLogo".into()];
    if env(super::ENV_SHELL_NO_PROFILE).as_deref() == Some("1") {
        argv.push("-NoProfile".into());
    }
    argv.extend(["-NoExit".into(), "-EncodedCommand".into(), encoded_prelude().into()]);
    argv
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
