//! Pure pieces of the terminal-host protocol: framing limits, the host state file,
//! the program allowlist, working-directory validation, scrollback and text tails.

use aether_run::agent::LaunchMode;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

/// Largest accepted protocol frame (one JSON line), in bytes.
pub const MAX_FRAME: usize = 1024 * 1024;
/// Exited sessions kept for their scrollback until forgotten; the oldest go first.
pub const MAX_EXITED_SESSIONS: usize = 16;
/// Raw scrollback kept per session, in bytes.
pub const SCROLLBACK_BYTES: usize = 1024 * 1024;
/// Maximum trailing bytes copied and ANSI-stripped for a `tail` read (keeps 1 MiB scrollback O(1) to tail).
pub const TAIL_SCAN_BYTES: usize = 64 * 1024;
/// Largest `tail` request, in lines.
pub const MAX_TAIL_LINES: usize = 400;
/// Output is coalesced into frames of at most this many bytes...
pub const OUTPUT_CHUNK: usize = 64 * 1024;
/// ...or this many milliseconds, whichever comes first.
pub const OUTPUT_INTERVAL_MS: u64 = 16;
/// Protocol version written to `host.json` and returned by `hello`.
pub const PROTOCOL_VERSION: u32 = 2;
/// Oldest host protocol whose messages this client still reads and writes. v2 changed no message, it only made the
/// version checked, so a v1 host is understood. A busy host from here up to `PROTOCOL_VERSION - 1` is joined to show
/// and close its terminals, and nothing new starts in it; a change that breaks messages raises this with the version.
pub const MIN_HOST_PROTOCOL: u32 = 1;

/// A host of an earlier protocol this client still understands (`MIN_HOST_PROTOCOL`).
pub fn older_host(version: u32) -> bool { (MIN_HOST_PROTOCOL..PROTOCOL_VERSION).contains(&version) }

/// Optional launch capabilities a host advertises in `hello` (`result.features`). The field is additive in protocol v2:
/// an older client ignores it, and an older host omits it. A client then decides by capabilities instead of requiring
/// the exact same `HOST_BUILD_ID`, so a newer or older Aether host can still launch agents.
pub const HOST_FEATURE_MISSION_WEB: &str = "missionWeb";
pub const HOST_FEATURE_PERMISSIONS: &str = "permissions";
pub const HOST_FEATURE_SHARED_CARGO: &str = "sharedCargoTarget";
pub const HOST_FEATURE_GENTLE_CHOICES: &str = "gentleChoices";
pub const HOST_FEATURE_OPENCODE: &str = "opencodeModel";
/// Can launch Claude Code in ultracode mode with a separate, explicit effort level.
pub const HOST_FEATURE_ULTRACODE_EFFORT: &str = "ultracodeEffort";
/// For clients built before cloud views had hosts of their own (`client::views`): they still ask the shared one.
pub const HOST_FEATURE_CLOUD: &str = "cloudView";
/// Everything this host applies beyond the v2 launch baseline (model and effort flags on argv).
pub const HOST_FEATURES: &[&str] = &[
    HOST_FEATURE_MISSION_WEB,
    HOST_FEATURE_PERMISSIONS,
    HOST_FEATURE_SHARED_CARGO,
    HOST_FEATURE_GENTLE_CHOICES,
    HOST_FEATURE_OPENCODE,
    HOST_FEATURE_ULTRACODE_EFFORT,
    HOST_FEATURE_CLOUD,
];

/// A protocol error with a short, fixed message (never raw OS or child output).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermError {
    pub code: String,
    pub message: String,
}

impl TermError {
    pub fn new(code: &str, message: &str) -> Self {
        TermError { code: code.to_string(), message: message.to_string() }
    }
    pub fn bad_request() -> Self { Self::new("bad_request", "Solicitud de terminal mal formada") }
    pub fn unknown_program() -> Self { Self::new("unknown_program", "Ese programa no está disponible") }
    pub fn program_missing() -> Self { Self::new("program_missing", "Ese programa no está instalado") }
    pub fn bad_cwd() -> Self { Self::new("bad_cwd", "La carpeta debe ser un directorio local existente") }
    pub fn not_found() -> Self { Self::new("not_found", "No existe esa sesión de terminal") }
    pub fn limit() -> Self { Self::new("limit", "Hay demasiadas terminales en ejecución") }
    pub fn spawn_failed() -> Self { Self::new("spawn_failed", "No se pudo iniciar la terminal") }
    pub fn bad_resume() -> Self { Self::new("bad_resume", "El id de la sesión a continuar no es válido") }
    pub fn resume_unsupported() -> Self { Self::new("resume_unsupported", "Ese programa no permite continuar sesiones") }
    pub fn host_outdated() -> Self { Self::new("host_outdated", "El host de terminales es de una versión anterior y no admite elegir modelo: ciérralo para que AETHER inicie uno nuevo") }
    pub fn host_stale() -> Self { Self::new("host_stale", "El host de terminales no confirma compatibilidad con las opciones elegidas. Se conservaron las terminales activas.") }
    pub fn host_build_mismatch() -> Self { Self::new("host_build_mismatch", "Este inicio requiere un host de terminales de la misma compilación de AETHER. Cierra las terminales abiertas del host anterior, si las hay, y vuelve a intentarlo.") }
    pub fn host_protocol_mismatch(host_version: u32, expected_version: u32, active_terminals: Option<usize>) -> Self {
        let message = match active_terminals {
            Some(n) if n > 0 => format!(
                "El host de terminales es de una versión anterior o incompatible (protocolo v{host_version}, esperado v{expected_version}) y tiene {n} {}; no se cerró para no interrumpirlas. Cuando terminen o las cierres, AETHER iniciará uno nuevo",
                if n == 1 { "terminal activa" } else { "terminales activas" }
            ),
            _ => format!(
                "El host de terminales es de una versión anterior o incompatible (protocolo v{host_version}, esperado v{expected_version}); ciérralo para que AETHER inicie uno nuevo"
            ),
        };
        Self::new("host_outdated", &message)
    }
    pub fn bad_launch() -> Self { Self::new("bad_launch", "El modelo o el esfuerzo elegido no es válido") }
    pub fn extension_unavailable() -> Self { Self::new("extension_unavailable", "No pude preparar la extensión que aplica el perfil a los subagentes de Gentle Shell; no se inicia para no usar otro modelo") }
    pub fn unknown_profile() -> Self { Self::new("unknown_profile", "Ese perfil de Gentle Shell no existe") }
    pub fn launch_unsupported() -> Self { Self::new("launch_unsupported", "Ese programa no permite elegir ese modelo o esfuerzo desde AETHER") }
    pub fn exited() -> Self { Self::new("exited", "La terminal ya finalizó") }
    pub fn alive() -> Self { Self::new("alive", "La terminal sigue en ejecución") }
    pub fn busy() -> Self { Self::new("busy", "Todavía hay terminales en ejecución") }
    pub fn io() -> Self { Self::new("io", "La terminal no aceptó la solicitud") }
    pub fn screen_changed() -> Self { Self::new("screen_changed", "La pantalla de la terminal cambió: no se envió nada") }
    pub fn unavailable() -> Self { Self::new("unavailable", "No se pudo iniciar el host de terminales") }
    pub fn timeout() -> Self { Self::new("timeout", "El host de terminales no respondió a tiempo") }
    pub fn disconnected() -> Self { Self::new("disconnected", "Se perdió la conexión con el host de terminales") }
    /// A missing observation is not an exit. Only retry idempotent reads/attachments, never input.
    pub(crate) fn link_interrupted(&self) -> bool {
        matches!(self.code.as_str(), "unavailable" | "timeout" | "disconnected")
    }
    pub fn internal() -> Self { Self::new("internal", "Error inesperado de la terminal") }
}

impl std::fmt::Display for TermError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TermError {}

/// Contents of `host.json`: where the running host listens and the secret it expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub version: u32,
}

pub fn read_host_info(path: &Path) -> Option<HostInfo> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes a private temporary file and renames it so readers never see half a file. On Unix,
/// the secret-bearing file is owner-only even if the containing directory is more permissive.
/// On Windows it retains the protected per-user parent directory's inherited ACL.
pub fn write_host_info(path: &Path, info: &HostInfo) -> io::Result<()> {
    let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), uuid::Uuid::new_v4().simple()));
    let bytes = serde_json::to_vec(info)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // Only clean up a file that this process actually created.
    let mut file = options.open(&tmp)?;
    let write = std::io::Write::write_all(&mut file, &bytes);
    drop(file);
    if let Err(error) = write {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e
    })
}

/// Existing one-to-one origin correlation, used by the host refreshers.
pub fn session_links(list: &[SessionInfo], events: &[crate::model::AgentEvent]) -> Vec<(String, String)> {
    crate::console_link::console_links(list, events)
}

#[cfg(test)]
mod session_correlation_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};

    fn native(id: &str) -> SessionInfo {
        let mut session: SessionInfo = serde_json::from_value(serde_json::json!({
            "id": id, "program": "codex", "title": "Codex", "cwd": "C:/work/project",
            "linkedSessionId": null, "startedMs": 1000, "alive": true, "exitCode": null
        })).unwrap();
        session.agents = vec![native_launch_run(id, "codex", &session.cwd, session.started_ms).unwrap()];
        session
    }
    fn event(project: Option<&str>) -> AgentEvent {
        let mut event = AgentEvent::new(Agent::Codex, "actual-session", 1100, Kind::SessionStart);
        event.project = project.map(str::to_owned);
        event
    }
    #[test]
    fn native_session_correlation_requires_unique_positive_project_evidence() {
        let host = native("host-1");
        let events = [event(Some("C:/work/project"))];
        assert_eq!(session_links(&[host.clone()], &events), vec![("host-1".into(), "actual-session".into())]);
        let previous_owner = native_launch_owner(&host).unwrap();
        let mut linked = host.clone();
        linked.linked_session_id = Some("actual-session".into());
        linked.agents.clear();
        assert!(!accepts_owner(&linked, &previous_owner), "a queued pre-link write is rejected");
        assert!(accepts_owner(&linked, &ExpectedOwner { session_id: "actual-session".into(), run_id: None }));
        assert!(session_links(&[linked], &events).is_empty(), "a bound host is never relinked");
        assert!(session_links(&[host.clone()], &[event(None)]).is_empty());
        let mut refresh = events[0].clone();
        refresh.kind = Kind::TurnEnd;
        assert!(session_links(&[host.clone()], &[refresh]).is_empty(), "a refreshed old session is not a new launch");
        assert!(session_links(&[host.clone()], &[event(Some("C:/elsewhere"))]).is_empty());
        assert!(session_links(&[host.clone(), native("host-2")], &events).is_empty());
        let mut other = events[0].clone();
        other.session_id = "other-session".into();
        assert!(session_links(&[host.clone()], &[events[0].clone(), other]).is_empty());
        let mut before = events[0].clone();
        before.ts = 999;
        assert!(session_links(&[host], &[before]).is_empty());
    }
}

/// Expected owner of a console card write. Run IDs are generated by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedOwner {
    pub session_id: String,
    #[serde(default)]
    pub run_id: Option<String>,
}

/// A native agent's host-minted launch identity, advertised through the existing
/// optional `agents` metadata. This is not a feed session: `host:<uuid>` is only
/// an input owner, with the hosted UUID as its run id. Legacy hosts advertise none.
pub fn native_launch_run(id: &str, program: &str, cwd: &str, started_ms: u64) -> Option<super::console::AgentRun> {
    if id.is_empty() || !matches!(program, "claude" | "codex" | "opencode" | "agy" | "gentle-shell") { return None; }
    Some(super::console::AgentRun {
        run_id: Some(id.into()), agent: program.into(), cwd: cwd.into(), started_ms,
        ended_ms: None, session_id: Some(format!("host:{id}")),
    })
}

/// Ownership advertised by a current native launch, never inferred from cwd.
pub fn native_launch_owner(s: &SessionInfo) -> Option<ExpectedOwner> {
    if !s.alive || s.linked_session_id.is_some() { return None; }
    let expected = native_launch_run(&s.id, &s.program, &s.cwd, s.started_ms)?;
    if s.agents.as_slice() != [expected.clone()] { return None; }
    Some(ExpectedOwner { session_id: expected.session_id?, run_id: expected.run_id })
}

/// The host uses this under its process/run-state lock through the actual write.
pub fn accepts_owner(s: &SessionInfo, owner: &ExpectedOwner) -> bool {
    // A cloud link is for display only. Even an exact owner cannot take control.
    if s.program == PROGRAM_CLOUD || !s.alive { return false; }
    if s.program == super::console::PROGRAM_SHELL {
        return owner.run_id.as_deref().filter(|id| !id.is_empty()).is_some_and(|id| {
            s.agents.iter().rev().find(|r| r.running()).is_some_and(|r| {
                r.run_id.as_deref() == Some(id) && r.session_id.as_deref() == Some(owner.session_id.as_str())
            })
        });
    }
    (owner.run_id.is_none() && s.linked_session_id.as_deref() == Some(owner.session_id.as_str()))
        || native_launch_owner(s).as_ref() == Some(owner)
}

/// One session as reported by `list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub program: String,
    pub title: String,
    pub cwd: String,
    pub linked_session_id: Option<String>,
    pub started_ms: u64,
    pub alive: bool,
    pub exit_code: Option<i64>,
    /// Milliseconds since the program last wrote output (since it started, if it never has). A host built
    /// before this field existed does not send it, which reads as `None`.
    #[serde(default)]
    pub idle_ms: Option<u64>,
    /// Console runs, newest last; or one host-owned native launch record before
    /// feed linking. Older hosts omit native records (writes then require a link).
    #[serde(default)]
    pub agents: Vec<super::console::AgentRun>,
}

/// One allowlisted program as reported by `programs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramInfo {
    pub id: String,
    pub label: String,
    pub available: bool,
    /// The program can continue an existing session (`spawn` with `resume`). A host built
    /// before this field existed does not send it, which reads as `false`.
    #[serde(default)]
    pub can_resume: bool,
}

/// Reads one `\n`-terminated frame of at most `max` bytes (without the newline).
/// `Ok(None)` is a clean end of stream; an oversize frame is `InvalidData`.
pub fn read_frame(reader: &mut impl BufRead, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut frame = Vec::new();
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated frame"))
            };
        }
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            if frame.len() + pos > max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
            }
            frame.extend_from_slice(&buf[..pos]);
            reader.consume(pos + 1);
            if frame.last() == Some(&b'\r') {
                frame.pop();
            }
            return Ok(Some(frame));
        }
        let len = buf.len();
        if frame.len() + len > max {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
        }
        frame.extend_from_slice(buf);
        reader.consume(len);
    }
}

/// Compares secrets without an early exit that would leak how many bytes matched.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fixed-capacity byte ring holding the most recent output of a session.
pub struct Ring {
    buf: VecDeque<u8>,
    cap: usize,
}

impl Ring {
    pub fn new(cap: usize) -> Self {
        Ring { buf: VecDeque::new(), cap }
    }
    pub fn push(&mut self, data: &[u8]) {
        let data = if data.len() > self.cap { &data[data.len() - self.cap..] } else { data };
        let overflow = (self.buf.len() + data.len()).saturating_sub(self.cap);
        self.buf.drain(..overflow);
        self.buf.extend(data);
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    pub fn contents(&self) -> Vec<u8> {
        let (a, b) = self.buf.as_slices();
        let mut out = Vec::with_capacity(self.buf.len());
        out.extend_from_slice(a);
        out.extend_from_slice(b);
        out
    }
    /// Up to the newest `max_bytes` of scrollback, copied directly from the ring slices without cloning the full buffer.
    pub fn tail_bytes(&self, max_bytes: usize) -> Vec<u8> {
        let take = self.buf.len().min(max_bytes);
        if take == 0 {
            return Vec::new();
        }
        let skip = self.buf.len() - take;
        let (a, b) = self.buf.as_slices();
        let mut out = Vec::with_capacity(take);
        if skip < a.len() {
            out.extend_from_slice(&a[skip..]);
            out.extend_from_slice(b);
        } else {
            out.extend_from_slice(&b[skip - a.len()..]);
        }
        out
    }
}

/// Turns raw terminal output into plain text lines: escape sequences are dropped,
/// `\r` restarts the line, backspace erases, and absolute cursor moves (`CSI H`/`f`,
/// which ConPTY uses instead of newlines when it repaints) start a new line.
/// This is a best-effort transcript, not a screen emulation.
pub fn strip_ansi(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut chars = text.chars().peekable();
    let break_line = |line: &mut String, lines: &mut Vec<String>| {
        lines.push(std::mem::take(line).trim_end().to_string());
    };
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut last = None;
                    for n in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&n) {
                            last = Some(n);
                            break;
                        }
                    }
                    if matches!(last, Some('H') | Some('f')) && !line.trim().is_empty() {
                        break_line(&mut line, &mut lines);
                    }
                }
                // OSC, DCS, SOS, PM, APC: skip until BEL or ESC \ (string terminator).
                Some(']') | Some('P') | Some('X') | Some('^') | Some('_') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // Charset selection and similar take one more character.
                Some('(') | Some(')') | Some('*') | Some('+') | Some('#') => {
                    chars.next();
                }
                _ => {}
            },
            '\n' => break_line(&mut line, &mut lines),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    continue;
                }
                line.clear();
            }
            '\x08' => {
                line.pop();
            }
            '\t' => line.push('\t'),
            c if (c as u32) < 0x20 || c == '\x7f' => {}
            c => line.push(c),
        }
    }
    if !line.trim().is_empty() {
        lines.push(line.trim_end().to_string());
    }
    lines
}

/// Slices `data` to at most the trailing `max_bytes`, advancing past any split leading
/// UTF-8 continuation bytes and partial first line when truncated so ANSI/UTF-8 stays aligned.
fn tail_window(data: &[u8], max_bytes: usize) -> &[u8] {
    if data.len() <= max_bytes {
        return data;
    }
    let mut start = data.len() - max_bytes;
    while start < data.len() && (data[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    let slice = &data[start..];
    if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
        if pos + 1 < slice.len() {
            return &slice[pos + 1..];
        }
    }
    slice
}

/// The last `n` lines of plain text. Runs of blank lines (ConPTY repaints produce many)
/// collapse into one, and trailing blank lines are dropped. Scans at most `TAIL_SCAN_BYTES`.
pub fn tail_lines(data: &[u8], n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    let mut lines = strip_ansi(tail_window(data, TAIL_SCAN_BYTES));
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    while lines.last().map_or(false, |l| l.is_empty()) {
        lines.pop();
    }
    let start = lines.len().saturating_sub(n.min(MAX_TAIL_LINES));
    lines.split_off(start)
}

/// Removes every occurrence of `seq` from `data`.
pub fn remove_all(data: &[u8], seq: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if !seq.is_empty() && data[i..].starts_with(seq) {
            i += seq.len();
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

pub const PROGRAM_GENTLE_SHELL: &str = "gentle-shell";
pub const PROGRAM_TEST_SHELL: &str = "test-shell";
pub const PROGRAM_CLAUDE: &str = "claude";
pub const PROGRAM_CODEX: &str = "codex";
pub const PROGRAM_OPENCODE: &str = "opencode";
/// Internal Compute viewer, never advertised as a CLI or launch choice.
pub(crate) const PROGRAM_CLOUD: &str = "cloud";
pub const PROGRAM_AGY: &str = "agy";

/// Longest and shortest session id accepted by `resume`.
const RESUME_ID_MIN: usize = 8;
const RESUME_ID_MAX: usize = 128;

/// A resolved allowlist entry: the exact argv the host starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProgram {
    pub argv: Vec<OsString>,
    /// Per-process environment additions, such as the Zsh console's `ZDOTDIR` and Claude's explicit effort override.
    pub env: Vec<(OsString, OsString)>,
    pub linked_session_id: Option<String>,
    /// Set for a Gentle Shell launch that chose a profile or a model: the host writes the extension and the one-shot handoff
    /// for it (`gentle_extension`) just before the spawn. The resolver itself writes nothing.
    pub handoff: Option<LaunchHandoff>,
}

/// What AETHER's extension must do on the new Gentle Shell session: bind `profile` (so subagents follow it) and put the
/// orchestrator back on `model`/`effort`, which Gentle Shell replaces with its default profile's at the session's own start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchHandoff {
    pub session_id: String,
    pub profile: Option<String>,
    /// The model the launch runs on: the one chosen, or the profile's orchestrator when none was.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A third-party CLI the host may start: fixed id, label and executable names. The user
/// never supplies any of these; the executable is looked up on the host's own `PATH`.
struct CliProgram {
    id: &'static str,
    label: &'static str,
    /// Candidate file names, in preference order, searched in every `PATH` directory.
    executables: &'static [&'static str],
}

#[cfg(windows)]
const CLI_PROGRAMS: [CliProgram; 4] = [
    CliProgram { id: PROGRAM_CLAUDE, label: "Claude Code", executables: &["claude.exe"] },
    CliProgram { id: PROGRAM_CODEX, label: "Codex", executables: &["codex.exe", "codex.cmd"] },
    CliProgram { id: PROGRAM_OPENCODE, label: "OpenCode", executables: &["opencode.exe", "opencode.cmd"] },
    CliProgram { id: PROGRAM_AGY, label: "Antigravity CLI", executables: &["agy.exe", "agy.cmd"] },
];
/// On Unix a program is a file with its bare name and an execute bit.
#[cfg(unix)]
const CLI_PROGRAMS: [CliProgram; 4] = [
    CliProgram { id: PROGRAM_CLAUDE, label: "Claude Code", executables: &["claude"] },
    CliProgram { id: PROGRAM_CODEX, label: "Codex", executables: &["codex"] },
    CliProgram { id: PROGRAM_OPENCODE, label: "OpenCode", executables: &["opencode"] },
    CliProgram { id: PROGRAM_AGY, label: "Antigravity CLI", executables: &["agy"] },
];

/// The executable names the host looks for to start a CLI program (empty for any other id), for the words of a refusal.
pub fn cli_executables(program_id: &str) -> &'static [&'static str] {
    CLI_PROGRAMS.iter().find(|c| c.id == program_id).map_or(&[], |c| c.executables)
}

#[cfg(windows)]
fn cmd_exe(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let root = env("SystemRoot").filter(|s| !s.is_empty()).unwrap_or_else(|| "C:\\Windows".to_string());
    PathBuf::from(root).join("System32").join("cmd.exe")
}

/// `%LOCALAPPDATA%\gentle-shell\bin\gentle-shell.cmd`; it may not exist.
#[cfg(windows)]
fn gentle_shell_cmd(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let local = env("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    Some(PathBuf::from(local).join("gentle-shell").join("bin").join("gentle-shell.cmd"))
}

/// The `gentle-shell` the user installed: the first one on the `PATH`, else `~/.local/bin/gentle-shell`. `None` when neither
/// is a runnable file (and `HOME` is not an absolute folder).
#[cfg(unix)]
fn gentle_shell_cmd(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    gentle_shell_found_by(env, find_in_path)
}

/// `gentle_shell_cmd` with the `PATH` search made by `find` (the program list passes its cached one).
#[cfg(unix)]
fn gentle_shell_found_by(env: &dyn Fn(&str) -> Option<String>, find: fn(&[&str], &dyn Fn(&str) -> Option<String>) -> Option<PathBuf>) -> Option<PathBuf> {
    find(&["gentle-shell"], env).or_else(|| {
        let home = PathBuf::from(env("HOME").filter(|s| !s.is_empty())?);
        let user_bin = home.join(".local").join("bin").join("gentle-shell");
        (home.is_absolute() && is_runnable(&user_bin)).then_some(user_bin)
    })
}

/// A file the host may start: it needs an execute bit (any of the three).
#[cfg(unix)]
pub(super) fn is_runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// A file the host may start: on Windows it only has to be a file.
#[cfg(windows)]
pub(super) fn is_runnable(path: &Path) -> bool {
    path.is_file()
}

fn test_shell_allowed(env: &dyn Fn(&str) -> Option<String>) -> bool {
    env(super::ENV_ALLOW_TEST_SHELL).as_deref() == Some("1")
}

/// A session id that is safe to put on a command line: 8..=128 characters of
/// `[A-Za-z0-9._-]`, not starting with `-` (it would be read as an option) or `.`, and
/// without `..`. Nothing else is ever passed to `cmd.exe` or to the program.
pub fn validate_resume_id(id: &str) -> Result<&str, TermError> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let ok = (RESUME_ID_MIN..=RESUME_ID_MAX).contains(&id.len())
        && id.chars().all(ok_char)
        && !id.starts_with(['-', '.'])
        && !id.contains("..");
    if ok { Ok(id) } else { Err(TermError::bad_resume()) }
}

/// The `PATH` entries that may be searched: absolute directories only, so never the working directory, an empty, relative,
/// quoted or unexpanded (`~`, `$HOME`) entry. The list is split by the platform's own rule.
#[cfg(unix)]
fn path_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let Some(path) = env("PATH") else { return Vec::new() };
    std::env::split_paths(&path).filter(|dir| dir.as_os_str().as_encoded_bytes().first() == Some(&b'/')).collect()
}

/// The `PATH` entries that may be searched: absolute `X:\` or `X:/` directories only
/// (never the working directory, relative or UNC entries). Surrounding quotes are dropped.
#[cfg(windows)]
fn path_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let Some(path) = env("PATH") else { return Vec::new() };
    path.split(';')
        .map(|d| d.trim().trim_matches('"').trim())
        .filter(|d| {
            let b = d.as_bytes();
            b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(windows)]
fn is_cmd_script(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// A `.cmd` path goes through `cmd.exe /c`, where these characters change how the line is parsed.
#[cfg(windows)]
pub(super) fn cmd_safe_path(path: &Path) -> bool {
    !path.to_string_lossy().chars().any(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '\0'))
}

/// Nothing parses a path on Unix (no `cmd.exe`: it is one argv element), so every spelling is fine except a NUL, which an
/// argv element cannot hold.
#[cfg(unix)]
pub(super) fn cmd_safe_path(path: &Path) -> bool {
    !path.to_string_lossy().contains('\0')
}

/// The first runnable candidate in the first `PATH` directory that has one.
fn find_in_path(names: &[&str], env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    for dir in path_dirs(env) {
        for name in names {
            let candidate = dir.join(name);
            #[cfg(windows)]
            let usable = !is_cmd_script(&candidate) || cmd_safe_path(&candidate);
            #[cfg(unix)]
            let usable = true;
            if is_runnable(&candidate) && usable {
                return Some(candidate);
            }
        }
    }
    None
}

/// How long the answer of one `PATH` walk is reused by the program list. The list is asked for about every 2 s and on
/// every launch/routing check; on Windows and WSL `PATH` often holds dozens to ~100 directories and one pass costs
/// hundreds of milliseconds to seconds.
const LISTING_TTL: std::time::Duration = std::time::Duration::from_secs(5);

/// The answers of recent `PATH` walks for the program list, by the exact `PATH` value and the names looked for. Only
/// `programs` reads it: a launch (`resolve_program`) always looks at the disk.
#[derive(Default)]
struct ListingCache(std::sync::Mutex<Vec<(String, Vec<String>, std::time::Instant, Option<PathBuf>)>>);

impl ListingCache {
    const MAX_ENTRIES: usize = 16;

    /// The answer of a walk made less than `ttl` before `now` for this `PATH` and these names; otherwise `walk()`, remembered.
    fn get(&self, path: &str, names: &[&str], now: std::time::Instant, ttl: std::time::Duration, walk: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
        let same = |entry: &(String, Vec<String>, std::time::Instant, Option<PathBuf>)| entry.0 == path && entry.1.iter().map(String::as_str).eq(names.iter().copied());
        if let Some(entry) = self.0.lock().unwrap().iter().find(|entry| same(entry) && now.saturating_duration_since(entry.2) < ttl) {
            return entry.3.clone();
        }
        let found = walk();
        let mut held = self.0.lock().unwrap();
        held.retain(|entry| !same(entry) && now.saturating_duration_since(entry.2) < ttl);
        while held.len() >= Self::MAX_ENTRIES { held.remove(0); }
        held.push((path.to_owned(), names.iter().map(|name| (*name).to_owned()).collect(), now, found.clone()));
        found
    }

    #[cfg(test)]
    fn len(&self) -> usize { self.0.lock().unwrap().len() }
}

/// `find_in_path` for the program list: the same answer, reused for a few seconds while `PATH` is the same value.
fn find_for_listing(names: &[&str], env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    static CACHE: std::sync::OnceLock<ListingCache> = std::sync::OnceLock::new();
    let Some(path) = env("PATH") else { return None };
    CACHE.get_or_init(ListingCache::default).get(&path, names, std::time::Instant::now(), LISTING_TTL, || find_in_path(names, env))
}

/// `target args...`: a `.cmd` shim runs through `cmd.exe /d /c`, anything else directly (everything, on Unix).
#[cfg_attr(unix, allow(unused_variables))]
fn launch(target: PathBuf, args: Vec<OsString>, env: &dyn Fn(&str) -> Option<String>) -> Vec<OsString> {
    #[cfg(windows)]
    let mut argv: Vec<OsString> = if is_cmd_script(&target) {
        vec![cmd_exe(env).into(), "/d".into(), "/c".into(), target.into()]
    } else {
        vec![target.into()]
    };
    #[cfg(unix)]
    let mut argv: Vec<OsString> = vec![target.into()];
    argv.extend(args);
    argv
}

/// The command line that runs `program_id` with only `args` (no session, model or profile), for a read-only question such as
/// listing its models: the program is found exactly as a launch finds it, and a `.cmd` shim goes through `cmd.exe /d /c`.
/// Gentle Shell gets `--` before `args`, as its launch does. `None` for an unknown program or one that is not installed.
pub fn query_argv(program_id: &str, args: &[&str], env: &dyn Fn(&str) -> Option<String>) -> Option<Vec<OsString>> {
    let mut rest: Vec<OsString> = Vec::new();
    let target = if program_id == PROGRAM_GENTLE_SHELL {
        rest.push("--".into());
        gentle_shell_cmd(env).filter(|p| p.is_file() && cmd_safe_path(p))?
    } else {
        find_in_path(cli_executables(program_id), env)?
    };
    rest.extend(args.iter().map(OsString::from));
    Some(launch(target, rest, env))
}

/// The programs the host can start. `test-shell` exists only with the test flag set.
pub fn programs(env: &dyn Fn(&str) -> Option<String>) -> Vec<ProgramInfo> {
    #[cfg(unix)]
    let gentle_shell = gentle_shell_found_by(env, find_for_listing);
    #[cfg(windows)]
    let gentle_shell = gentle_shell_cmd(env);
    let mut out = vec![ProgramInfo {
        id: PROGRAM_GENTLE_SHELL.into(),
        label: "Gentle Shell".into(),
        available: gentle_shell.map_or(false, |p| p.is_file()),
        can_resume: true,
    }];
    for cli in &CLI_PROGRAMS {
        out.push(ProgramInfo {
            id: cli.id.into(),
            label: cli.label.into(),
            available: find_for_listing(cli.executables, env).is_some(),
            can_resume: true,
        });
    }
    out.push(ProgramInfo {
        id: super::console::PROGRAM_SHELL.into(),
        label: "Consola".into(),
        available: super::console::shell_exe(env).is_file(),
        can_resume: false,
    });
    if test_shell_allowed(env) {
        out.push(ProgramInfo { id: PROGRAM_TEST_SHELL.into(), label: "Test shell".into(), available: true, can_resume: false });
    }
    out
}

/// What a client leaves out of a launch on a busy host that cannot apply it, instead of refusing to launch at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchAdaptation {
    /// The host does not share the Cargo target directory between worktrees; the agent compiles in its own target.
    SharedCargoTarget,
    /// The host cannot apply the mission's CLI web policy; the task still carries the policy instruction.
    MissionWeb,
}

/// Result of the read-only compatibility check before a launch: `blocker` is why the launch cannot happen on the open
/// busy host (also when it cannot be confirmed idle); `adaptations` is what the launch will leave out on it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchCompatibility {
    pub blocker: Option<TermError>,
    pub adaptations: Vec<LaunchAdaptation>,
}

/// Internal capability. The public wrapper keeps LaunchOptions usable via
/// struct update syntax by other crates without exporting a token constructor.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionWeb(pub(crate) crate::aether::mission_web::LaunchConfig);

/// What a launch may choose besides the program: the model and the reasoning effort. Both are checked before anything is
/// looked up and each program gets them through its own flags; nothing else of the caller's reaches argv.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Picker-only intent. A serialized assistant proposal cannot turn on an agent workflow.
    #[serde(skip)]
    pub mode: Option<LaunchMode>,
    /// A saved Gentle Shell profile; the host resolves it from its own `profiles.json`, so the caller never supplies its model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The permission mode a resumed session continues with (`validate_permissions`): the CLI does not restore it, it
    /// takes the one of the user's settings, which may be a wider one. Read by AETHER from the session's own record,
    /// never accepted through a serialized assistant proposal, and refused for a new session.
    #[serde(skip)]
    pub permissions: Option<String>,
    /// Internal launch intent; never accepted through a serialized assistant proposal.
    #[doc(hidden)]
    #[serde(skip)]
    pub shared_cargo_target: bool,
    /// Aether-owned, per-mission MCP file. Never accepted from a serialized proposal.
    #[doc(hidden)]
    #[serde(skip)]
    pub mission_web: Option<MissionWeb>,
}

impl LaunchOptions {
    pub fn is_empty(&self) -> bool { self.model.is_none() && self.effort.is_none() && self.mode.is_none() && self.profile.is_none() && self.permissions.is_none() && self.mission_web.is_none() }

    /// Only an explicit level beside ultracode needs the host to apply a child environment override.
    pub(super) fn ultracode_effort(&self) -> Option<&str> {
        self.effort.as_deref().filter(|e| self.mode == Some(LaunchMode::Ultracode) && *e != LaunchMode::Ultracode.as_str())
    }

    /// The `model`, `effort`, `profile` and `permissions` fields of a host request: absent or null is "not chosen", anything but text is a bad request.
    pub fn from_request(request: &serde_json::Value) -> Result<Self, TermError> {
        let field = |name: &str| match request.get(name) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(value) => value.as_str().map(|s| Some(s.to_string())).ok_or_else(TermError::bad_request),
        };
        let mission_web = match request.get("missionWeb") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => {
                let config: crate::aether::mission_web::LaunchConfig = serde_json::from_value(value.clone()).map_err(|_| TermError::bad_request())?;
                if !config.valid() { return Err(TermError::bad_request()); }
                Some(MissionWeb(config))
            }
        };
        // Swarm is sent with the first task. The host accepts only Claude's launch-time mode.
        let mode = match field("mode")?.as_deref() {
            None => None,
            Some("ultracode") => Some(LaunchMode::Ultracode),
            _ => return Err(TermError::bad_request()),
        };
        Ok(LaunchOptions { model: field("model")?, effort: field("effort")?, mode, profile: field("profile")?, permissions: field("permissions")?, mission_web, ..Self::default() })
    }
}

/// The permission modes of Claude Code's `--permission-mode`.
const CLAUDE_PERMISSIONS: [&str; 6] = ["acceptEdits", "auto", "bypassPermissions", "dontAsk", "manual", "plan"];
/// Codex's `--ask-for-approval` and `--sandbox` values; its mode is written `<approval>/<sandbox>`.
const CODEX_APPROVALS: [&str; 2] = ["never", "on-request"];
const CODEX_SANDBOXES: [&str; 3] = ["danger-full-access", "read-only", "workspace-write"];

/// The arguments that resume a session of `program` with the permission mode `mode`: only an exact listed value, and only
/// for the programs that take one. Anything else is refused, never passed on.
pub fn permission_flags(program: &str, mode: &str) -> Result<Vec<OsString>, TermError> {
    let listed = |values: &[&'static str], value: &str| values.iter().copied().find(|v| *v == value).ok_or_else(TermError::bad_launch);
    match program {
        PROGRAM_CLAUDE => Ok(vec!["--permission-mode".into(), listed(&CLAUDE_PERMISSIONS, mode)?.into()]),
        PROGRAM_CODEX => {
            let (approval, sandbox) = mode.split_once('/').ok_or_else(TermError::bad_launch)?;
            Ok(vec!["--ask-for-approval".into(), listed(&CODEX_APPROVALS, approval)?.into(), "--sandbox".into(), listed(&CODEX_SANDBOXES, sandbox)?.into()])
        }
        _ => Err(TermError::launch_unsupported()),
    }
}

const MODEL_MAX: usize = 100;
const EFFORT_MAX: usize = 64;

/// A model name that is safe on a command line: 1..=100 characters of `[A-Za-z0-9._:/@+-]`, not starting with `-` or `.` and
/// without `..` (it would read as an option, a hidden name or a path escape).
pub fn validate_model(model: &str) -> Result<&str, TermError> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '@' | '+' | '-');
    let ok = (1..=MODEL_MAX).contains(&model.len()) && model.chars().all(ok_char) && !model.starts_with(['-', '.']) && !model.contains("..");
    if ok { Ok(model) } else { Err(TermError::bad_launch()) }
}

/// A reasoning effort or mode token discovered from any provider: 1..=64 lowercase ASCII letters, digits or `_ - .`,
/// starting with a letter or digit and without `..`. It is passed on a command line and inside Codex's `-c` value, so
/// quotes, spaces, path escapes and shell syntax are refused rather than matched against a fixed list of levels.
pub fn validate_effort(effort: &str) -> Result<&str, TermError> {
    let ok_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.');
    let ok = (1..=EFFORT_MAX).contains(&effort.len())
        && effort.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !effort.contains("..")
        && effort.chars().all(ok_char);
    if ok { Ok(effort) } else { Err(TermError::bad_launch()) }
}

/// `options` with the orchestrator model and thinking of its Gentle Shell profile filled in where the caller chose none. Only
/// Gentle Shell has profiles; the result still goes through `validate_model`/`validate_effort`, so a bad file cannot inject argv.
fn with_profile(id: &str, options: &LaunchOptions, env: &dyn Fn(&str) -> Option<String>) -> Result<LaunchOptions, TermError> {
    if id == PROGRAM_GENTLE_SHELL {
        let mut out = options.clone();
        if let Some(name) = out.profile.as_deref() {
            let canonical = super::gentle_profiles::canonical_name(name);
            let (model, thinking) = super::gentle_profiles::orchestrator(env, canonical)?;
            out.model = out.model.or(Some(model));
            out.effort = out.effort.or(thinking);
            out.profile = Some(canonical.to_owned());
        }
        if let Some(model) = out.model.as_deref() {
            let (norm_model, norm_effort) = super::gentle_profiles::normalize_bridge_model(model, out.effort.as_deref());
            out.model = Some(norm_model);
            if out.effort.is_none() {
                out.effort = norm_effort;
            }
        }
        return Ok(out);
    }
    if options.profile.is_some() {
        return Err(TermError::launch_unsupported());
    }
    Ok(options.clone())
}

/// The flags that carry `options` for program `id`. A program that cannot take one of them refuses instead of ignoring it, so a
/// launch never starts on a different model than the one asked for.
fn launch_flags(id: &str, options: &LaunchOptions) -> Result<Vec<OsString>, TermError> {
    let model = options.model.as_deref().map(validate_model).transpose()?;
    let effort = options.effort.as_deref().map(validate_effort).transpose()?;
    if let Some(mode) = options.mode {
        mode.validate(id).map_err(|_| TermError::launch_unsupported())?;
    }
    let effort = if options.mode == Some(LaunchMode::Ultracode) { Some(LaunchMode::Ultracode.as_str()) } else { effort };
    let mut out: Vec<OsString> = Vec::new();
    let (model_flag, effort_flag): (&str, Option<&str>) = match id {
        PROGRAM_CLAUDE => ("--model", Some("--effort")),
        PROGRAM_CODEX => ("-m", Some("-c")),
        PROGRAM_GENTLE_SHELL => ("--model", Some("--thinking")),
        // AGY's effort is the suffix of its model id; OpenCode has no effort flag.
        PROGRAM_AGY | PROGRAM_OPENCODE => ("--model", None),
        _ if options.is_empty() => return Ok(out),
        _ => return Err(TermError::launch_unsupported()),
    };
    if let Some(model) = model {
        out.extend([model_flag.into(), model.into()]);
    }
    if let Some(effort) = effort {
        let flag = effort_flag.ok_or_else(TermError::launch_unsupported)?;
        out.push(flag.into());
        out.push(if id == PROGRAM_CODEX { format!("model_reasoning_effort={effort}").into() } else { effort.into() });
    }
    Ok(out)
}

/// Maps a program id to the command line. The UI never supplies a path or arguments.
pub fn resolve_program(id: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<ResolvedProgram, TermError> {
    resolve_program_resume(id, None, env)
}

/// Like [`resolve_program`], continuing the session `resume` when given. The id is validated
/// before anything else is looked up, and it is the only caller-supplied text that reaches argv.
pub fn resolve_program_resume(
    id: &str,
    resume: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<ResolvedProgram, TermError> {
    resolve_program_launch(id, resume, &LaunchOptions::default(), env)
}

/// [`resolve_program_resume`] plus the model and effort in `options`, validated before the program is looked up.
pub fn resolve_program_launch(
    id: &str,
    resume: Option<&str>,
    options: &LaunchOptions,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<ResolvedProgram, TermError> {
    if id == PROGRAM_CLOUD {
        if options != &LaunchOptions::default() {
            return Err(TermError::launch_unsupported());
        }
        let run = resume.filter(|r| {
            r.len() == 32 && r.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        }).ok_or_else(TermError::bad_resume)?;
        let exe = std::env::current_exe().map_err(|_| TermError::spawn_failed())?;
        return Ok(ResolvedProgram {
            argv: vec![exe.into_os_string(), "--aether-cloud-terminal".into(), run.into()],
            env: Vec::new(),
            linked_session_id: Some(format!("cloud-{run}")),
            handoff: None,
        });
    }
    let known = id == PROGRAM_GENTLE_SHELL || id == super::console::PROGRAM_SHELL || CLI_PROGRAMS.iter().any(|c| c.id == id) || (id == PROGRAM_TEST_SHELL && test_shell_allowed(env));
    if !known {
        return Err(TermError::unknown_program());
    }
    let linked_resume = resume.map(str::to_string);
    let resume = match (id, resume) {
        (PROGRAM_AGY, Some(r)) => Some(validate_resume_id(r.strip_prefix("agy:").unwrap_or(r))?),
        (_, Some(r)) => Some(validate_resume_id(r)?),
        (_, None) => None,
    };
    if resume.is_some() && (id == PROGRAM_TEST_SHELL || id == super::console::PROGRAM_SHELL) {
        return Err(TermError::resume_unsupported());
    }
    let options = &with_profile(id, options, env)?;
    if let Some(config) = &options.mission_web {
        if !config.0.valid() || resume.is_some() || !matches!(id, PROGRAM_CLAUDE | PROGRAM_CODEX | PROGRAM_OPENCODE) { return Err(TermError::launch_unsupported()); }
    }
    let mut flags = launch_flags(id, options)?;
    if let Some(mode) = &options.permissions {
        // Only a session that already ran with a mode continues with it: a new one takes the user's own settings.
        if resume.is_none() { return Err(TermError::launch_unsupported()); }
        flags.extend(permission_flags(id, mode)?);
    }
    match id {
        super::console::PROGRAM_SHELL => {
            if !super::console::shell_exe(env).is_file() {
                return Err(TermError::program_missing());
            }
            Ok(ResolvedProgram { argv: super::console::shell_argv(env), env: super::console::shell_env(env), linked_session_id: None, handoff: None })
        }
        PROGRAM_GENTLE_SHELL => {
            let script = gentle_shell_cmd(env).filter(|p| p.is_file()).ok_or_else(TermError::program_missing)?;
            // A new session gets a fresh id; resuming reuses the given one (Pi creates the
            // session when missing and continues it when it exists).
            let session = resume.map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let mut args: Vec<OsString> = vec!["--".into(), "--session-id".into(), session.clone().into()];
            // A profile or a model also loads AETHER's extension (`-e`): it binds the whole profile to this session so its
            // subagents follow it, and it restores the orchestrator, because Gentle Shell (4.9.0 and later) switches a new
            // session to its default profile's orchestrator at start whatever `--model/--thinking` say. The flags stay as the
            // fallback for older versions. Only the path is computed here.
            let handoff = if options.profile.is_some() || options.model.is_some() {
                args.extend(["-e".into(), super::gentle_extension::extension_path(env)?.into()]);
                Some(LaunchHandoff { session_id: session.clone(), profile: options.profile.clone(), model: options.model.clone(), effort: options.effort.clone() })
            } else { None };
            args.extend(flags);
            Ok(ResolvedProgram { argv: launch(script, args, env), env: Vec::new(), linked_session_id: Some(session), handoff })
        }
        PROGRAM_TEST_SHELL => Ok(ResolvedProgram {
            #[cfg(windows)]
            argv: vec![cmd_exe(env).into(), "/d".into(), "/q".into(), "/k".into()],
            #[cfg(unix)]
            argv: vec!["/bin/sh".into()],
            env: Vec::new(),
            linked_session_id: None,
            handoff: None,
        }),
        _ => {
            let cli = CLI_PROGRAMS.iter().find(|c| c.id == id).ok_or_else(TermError::unknown_program)?;
            let target = find_in_path(cli.executables, env).ok_or_else(TermError::program_missing)?;
            // Claude accepts a client-minted session UUID. Publish exactly the ID
            // passed to the process, so its first hook/transcript joins the hosted
            // row without directory/time heuristics (including concurrent launches).
            let seeded = (id == PROGRAM_CLAUDE && resume.is_none()).then(|| uuid::Uuid::new_v4().to_string());
            let mut args: Vec<OsString> = match (id, resume) {
                (PROGRAM_CLAUDE, None) => vec!["--session-id".into(), seeded.as_ref().unwrap().into()],
                (_, None) => Vec::new(),
                (PROGRAM_CLAUDE, Some(r)) => vec!["--resume".into(), r.into()],
                (PROGRAM_CODEX, Some(r)) => vec!["resume".into(), r.into()],
                (PROGRAM_AGY, Some(r)) => vec!["--conversation".into(), r.into()],
                (_, Some(r)) => vec!["--session".into(), r.into()], // opencode
            };
            // The root TUI treats `!` in the first instruction as a shell shortcut. Mini takes literal task text
            // and supports model selection. Preserve the original UI when simply resuming without a model.
            if id == PROGRAM_OPENCODE && (resume.is_none() || options.model.is_some()) { args.insert(0, "mini".into()); }
            args.extend(flags);
            let mut additions = match &options.mission_web {
                Some(config) => config.0.configure(id, &mut args, env)?,
                None => Vec::new(),
            };
            if let Some(level) = options.ultracode_effort() {
                // Claude has one --effort flag. The validated level applies to this child alone.
                additions.push(("CLAUDE_CODE_EFFORT_LEVEL".into(), level.into()));
            }
            Ok(ResolvedProgram { argv: launch(target, args, env), env: additions, linked_session_id: linked_resume.or(seeded), handoff: None })
        }
    }
}

/// Accepts only an absolute `/...` path to an existing directory that `is_remote` does not place on a network file system.
/// A relative path, a NUL, a name longer than 1024 bytes and a file are rejected; nothing is looked up for a spelling that is.
#[cfg(unix)]
pub fn validate_cwd(cwd: &str, is_remote: &dyn Fn(&Path) -> bool) -> Result<PathBuf, TermError> {
    if !cwd.starts_with('/') || cwd.contains('\0') || cwd.len() > 1024 {
        return Err(TermError::bad_cwd());
    }
    let path = PathBuf::from(cwd);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() && !is_remote(&path) => Ok(path),
        _ => Err(TermError::bad_cwd()),
    }
}

/// Accepts only an absolute `X:\...` path to an existing directory on a local drive.
/// UNC, `\\?\` and `\\.\` device paths, drive-relative paths and files are rejected.
#[cfg(windows)]
pub fn validate_cwd(cwd: &str, is_remote_drive: &dyn Fn(char) -> bool) -> Result<PathBuf, TermError> {
    let b = cwd.as_bytes();
    let drive_absolute = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if !drive_absolute || cwd.contains('\0') || cwd.len() > 1024 {
        return Err(TermError::bad_cwd());
    }
    if is_remote_drive(b[0] as char) {
        return Err(TermError::bad_cwd());
    }
    let path = PathBuf::from(cwd);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => Ok(path),
        _ => Err(TermError::bad_cwd()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn query_argv_has_no_answer_for_an_unknown_or_missing_program() {
        let on_path = FakePath::of(&["claude"]);
        assert_eq!(query_argv("nope", &["models"], &on_path.env()), None);
        assert_eq!(query_argv(PROGRAM_CODEX, &["models"], &on_path.env()), None);
        assert_eq!(query_argv(PROGRAM_GENTLE_SHELL, &["--list-models"], &no_env), None);
    }

    #[test]
    fn query_argv_runs_the_found_program_with_only_the_given_arguments() {
        let on_path = FakePath::of(&["opencode"]);
        let argv = query_argv(PROGRAM_OPENCODE, &["models"], &on_path.env()).unwrap();
        let want = launch(on_path.dir.join(shim("opencode")), vec!["models".into()], &on_path.env());
        assert_eq!(argv, want);
        assert_eq!(argv.last().unwrap(), "models");

        let dir = std::env::temp_dir().join(format!("radar-term-q-{}", uuid::Uuid::new_v4()));
        let script = install_gentle(&dir);
        let argv = query_argv(PROGRAM_GENTLE_SHELL, &["--list-models"], &gentle_env(&dir)).unwrap();
        assert_eq!(argv, launch(script, vec!["--".into(), "--list-models".into()], &gentle_env(&dir)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn frames_split_on_newlines_and_strip_cr() {
        let mut r = Cursor::new(b"{\"a\":1}\r\n{\"b\":2}\n".to_vec());
        assert_eq!(read_frame(&mut r, 64).unwrap().unwrap(), b"{\"a\":1}");
        assert_eq!(read_frame(&mut r, 64).unwrap().unwrap(), b"{\"b\":2}");
        assert!(read_frame(&mut r, 64).unwrap().is_none());
    }

    #[test]
    fn oversize_frames_are_rejected_with_or_without_newline() {
        let mut r = Cursor::new(vec![b'x'; 65]);
        assert_eq!(read_frame(&mut r, 64).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let mut line = vec![b'x'; 65];
        line.push(b'\n');
        let mut r = Cursor::new(line);
        assert_eq!(read_frame(&mut r, 64).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let mut exact = vec![b'x'; 64];
        exact.push(b'\n');
        assert_eq!(read_frame(&mut Cursor::new(exact), 64).unwrap().unwrap().len(), 64);
    }

    #[test]
    fn oversize_frame_spanning_small_buffers_is_rejected() {
        let data = vec![b'y'; 300];
        let mut r = io::BufReader::with_capacity(16, Cursor::new(data));
        assert_eq!(read_frame(&mut r, 100).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn truncated_frame_is_an_error() {
        let mut r = Cursor::new(b"{\"a\"".to_vec());
        assert_eq!(read_frame(&mut r, 64).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn native_launch_owner_is_current_alive_and_never_a_shell_or_replaced_run() {
        let mut s = SessionInfo {
            id: "launch".into(), program: "codex".into(), title: "native".into(), cwd: "/repo".into(),
            linked_session_id: None, started_ms: 10, alive: true, exit_code: None, idle_ms: None,
            agents: vec![native_launch_run("launch", "codex", "/repo", 10).unwrap()],
        };
        let owner = native_launch_owner(&s).unwrap();
        assert!(accepts_owner(&s, &owner));
        let legacy: SessionInfo = serde_json::from_value(serde_json::json!({
            "id": "legacy", "program": "codex", "title": "old", "cwd": "/repo",
            "startedMs": 1, "alive": true, "exitCode": null, "linkedSessionId": null,
        })).unwrap();
        assert!(native_launch_owner(&legacy).is_none());
        assert!(!accepts_owner(&legacy, &owner));
        for wrong in [ExpectedOwner { session_id: "other".into(), ..owner.clone() },
            ExpectedOwner { run_id: Some("replaced".into()), ..owner.clone() },
            ExpectedOwner { run_id: None, ..owner.clone() }] {
            assert!(!accepts_owner(&s, &wrong));
        }
        s.id = "replacement".into();
        assert!(!accepts_owner(&s, &owner));
        s.id = "launch".into();
        s.alive = false;
        assert!(!accepts_owner(&s, &owner));
        s.alive = true;
        s.linked_session_id = Some("feed".into());
        assert!(!accepts_owner(&s, &owner));
        assert!(accepts_owner(&s, &ExpectedOwner { session_id: "feed".into(), run_id: None }));
        s.linked_session_id = None;
        s.program = super::super::console::PROGRAM_SHELL.into();
        s.agents.clear();
        assert!(!accepts_owner(&s, &owner), "no shell prompt writes");
        s.agents.push(super::super::console::AgentRun { run_id: Some("run-1".into()),
            agent: "codex".into(), cwd: "/other".into(), started_ms: 20, ended_ms: None,
            session_id: Some("feed".into()) });
        let console = ExpectedOwner { session_id: "feed".into(), run_id: Some("run-1".into()) };
        assert!(accepts_owner(&s, &console));
        s.agents[0].run_id = Some("run-2".into());
        assert!(!accepts_owner(&s, &console));
        assert!(!accepts_owner(&s, &owner));
    }

    #[test]
    fn token_compare() {
        assert!(constant_time_eq(b"abcd", b"abcd"));
        assert!(!constant_time_eq(b"abcd", b"abce"));
        assert!(!constant_time_eq(b"abcd", b"abc"));
        assert!(!constant_time_eq(b"", b"a"));
        assert_eq!(to_hex(&[0, 15, 255]), "000fff");
    }

    #[test]
    fn ring_keeps_only_the_newest_bytes() {
        let mut ring = Ring::new(8);
        ring.push(b"abc");
        ring.push(b"defgh");
        assert_eq!(ring.contents(), b"abcdefgh");
        ring.push(b"ij");
        assert_eq!(ring.contents(), b"cdefghij");
        ring.push(b"0123456789AB");
        assert_eq!(ring.contents(), b"456789AB");
        assert_eq!(ring.len(), 8);
        assert!(Ring::new(4).is_empty());
    }

    #[test]
    fn ansi_is_stripped_for_tail() {
        let raw = b"\x1b[?25l\x1b[2J\x1b[H\x1b]0;title\x07C:\\work>echo hi\r\nhi\r\n\x1b[32mgreen\x1b[0m\r\nprogress 10%\rprogress 99%\r\nab\x08c\r\n\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\r\n";
        let lines = strip_ansi(raw);
        assert_eq!(lines, vec!["C:\\work>echo hi", "hi", "green", "progress 99%", "ac", "link"]);
    }

    #[test]
    fn cursor_moves_break_lines_and_tail_limits_count() {
        let raw = b"one\x1b[2;1Htwo\x1b[3;1Hthree\r\n\r\n";
        assert_eq!(strip_ansi(raw), vec!["one", "two", "three", ""]);
        assert_eq!(tail_lines(raw, 2), vec!["two", "three"]);
        assert_eq!(tail_lines(raw, 0), Vec::<String>::new());
        assert_eq!(tail_lines(b"a\n\n\n\nb\n\n\n", 10), vec!["a", "", "b"], "blank runs collapse");
        let many: Vec<u8> = (0..1000).flat_map(|i| format!("l{i}\n").into_bytes()).collect();
        let tail = tail_lines(&many, 10_000);
        assert_eq!(tail.len(), MAX_TAIL_LINES);
        assert_eq!(tail.last().unwrap(), "l999");
    }

    #[test]
    fn ring_tail_bytes_and_tail_lines_bound_large_scrollback_on_utf8_and_newline_boundaries() {
        let mut ring = Ring::new(SCROLLBACK_BYTES);
        // Push > 200 KiB of multi-byte UTF-8 + ANSI lines so wrap/window cuts fall mid-buffer.
        for i in 0..4_000usize {
            let line = format!("\x1b[32mlínea-{i:04}-áéíóú-payload-padding-0123456789\x1b[0m\n");
            ring.push(line.as_bytes());
        }
        assert!(ring.len() > TAIL_SCAN_BYTES * 2);
        assert_eq!(ring.tail_bytes(0), Vec::<u8>::new());
        let suffix = ring.tail_bytes(TAIL_SCAN_BYTES + 1);
        assert_eq!(suffix.len(), TAIL_SCAN_BYTES + 1);
        let full = ring.contents();
        assert_eq!(suffix.as_slice(), &full[full.len() - (TAIL_SCAN_BYTES + 1)..]);

        let lines = tail_lines(&suffix, 5);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], "línea-3995-áéíóú-payload-padding-0123456789");
        assert_eq!(lines[4], "línea-3999-áéíóú-payload-padding-0123456789");
        // Verify lines inside the 64 KiB window are clean (no replacement char or leaked ANSI fragment).
        let window_lines = tail_lines(&full, MAX_TAIL_LINES);
        assert_eq!(window_lines.len(), MAX_TAIL_LINES);
        assert!(window_lines.iter().all(|l| l.starts_with("línea-") && !l.contains('\u{FFFD}') && !l.contains('\x1b')));
    }

    #[test]
    fn a_listing_walk_is_reused_for_the_same_path_until_it_expires_and_never_for_another_path() {
        use std::cell::Cell;
        use std::time::{Duration, Instant};
        let cache = ListingCache::default();
        let (walks, t0) = (Cell::new(0), Instant::now());
        let ttl = Duration::from_secs(5);
        let found = |name: &str| { walks.set(walks.get() + 1); Some(PathBuf::from(format!("/usr/bin/{name}"))) };
        // First answer walks; the same PATH and names a moment later reuse it, whatever the walk would say now.
        assert_eq!(cache.get("/usr/bin:/bin", &["claude"], t0, ttl, || found("claude")), Some(PathBuf::from("/usr/bin/claude")));
        assert_eq!(cache.get("/usr/bin:/bin", &["claude"], t0 + Duration::from_secs(4), ttl, || None), Some(PathBuf::from("/usr/bin/claude")), "hit");
        assert_eq!(walks.get(), 1);
        // Expired: it walks again, and a program that vanished reads as absent.
        assert_eq!(cache.get("/usr/bin:/bin", &["claude"], t0 + Duration::from_secs(5), ttl, || { walks.set(walks.get() + 1); None }), None, "expiry");
        assert_eq!(walks.get(), 2);
        // The new answer is the one reused afterwards, absent ones included.
        assert_eq!(cache.get("/usr/bin:/bin", &["claude"], t0 + Duration::from_secs(6), ttl, || found("claude")), None);
        assert_eq!(walks.get(), 2);
        // Another PATH or other names never share an answer.
        assert_eq!(cache.get("/opt/bin", &["claude"], t0 + Duration::from_secs(6), ttl, || found("claude")), Some(PathBuf::from("/usr/bin/claude")), "changed PATH");
        assert_eq!(cache.get("/usr/bin:/bin", &["codex"], t0 + Duration::from_secs(6), ttl, || found("codex")), Some(PathBuf::from("/usr/bin/codex")), "other names");
        assert_eq!(walks.get(), 4);
    }

    #[test]
    fn the_cache_of_walks_never_grows_without_bound() {
        use std::time::{Duration, Instant};
        let cache = ListingCache::default();
        let now = Instant::now();
        for i in 0..200 { cache.get(&format!("/p{i}"), &["x"], now, Duration::from_secs(5), || None); }
        assert!(cache.len() <= ListingCache::MAX_ENTRIES);
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_launch_looks_at_the_disk_and_not_at_the_cached_program_list() {
        let dir = std::env::temp_dir().join(format!("aether-programs-win-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().into_owned();
        let env = |k: &str| (k == "PATH").then(|| path.clone());
        let listed = |id: &str| programs(&env).into_iter().find(|p| p.id == id).unwrap().available;
        std::fs::write(dir.join("codex.cmd"), "@echo off\r\n").unwrap();
        assert!(listed("codex"));
        assert!(!listed("claude"));
        // `resolve_program` (a launch) never uses the cache: it sees a program added a moment ago.
        std::fs::write(dir.join("claude.exe"), b"MZ").unwrap();
        assert!(resolve_program("claude", &env).is_ok(), "a start looks at the disk, not at the list");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_looks_at_the_disk_and_not_at_the_cached_program_list() {
        let dir = std::env::temp_dir().join(format!("aether-programs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().into_owned();
        let env = |k: &str| (k == "PATH").then(|| path.clone());
        let listed = |id: &str| programs(&env).into_iter().find(|p| p.id == id).unwrap().available;
        let tool = dir.join("codex");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(listed("codex"));
        assert!(!listed("claude"));
        // `resolve_program` (a launch) never uses the cache: it sees a program added a moment ago.
        let late = dir.join("claude");
        std::fs::write(&late, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&late, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(resolve_program("claude", &env).is_ok(), "a start looks at the disk, not at the list");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remove_all_drops_every_occurrence() {
        assert_eq!(remove_all(b"\x1b[6nab\x1b[6n\x1b[6nc\x1b[6", b"\x1b[6n"), b"abc\x1b[6");
        assert_eq!(remove_all(b"", b"\x1b[6n"), b"");
        assert_eq!(remove_all(b"xyz", b""), b"xyz");
    }

    const CLOUD_RUN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn cloud_is_internal_and_resolves_only_to_the_current_executable_and_run() {
        assert!(!programs(&no_env).iter().any(|p| p.id == "cloud"));
        let p = resolve_program_resume("cloud", Some(CLOUD_RUN), &|_| panic!("no CLI lookup")).unwrap();
        assert_eq!(p.argv, vec![
            std::env::current_exe().unwrap().into_os_string(),
            "--aether-cloud-terminal".into(), CLOUD_RUN.into(),
        ]);
        assert_eq!(p.linked_session_id, Some(format!("cloud-{CLOUD_RUN}")));
        assert!(p.env.is_empty() && p.handoff.is_none());
    }

    #[test]
    fn cloud_requires_exact_lowercase_hex_and_no_launch_choices() {
        assert_eq!(resolve_program("cloud", &no_env).unwrap_err().code, "bad_resume");
        for bad in [String::new(), CLOUD_RUN[..31].into(), format!("{CLOUD_RUN}0"),
            CLOUD_RUN.to_uppercase(), CLOUD_RUN.replace('f', "g"), CLOUD_RUN.replace('a', ";"),
            format!("cloud-{CLOUD_RUN}")] {
            assert_eq!(resolve_program_resume("cloud", Some(&bad), &no_env).unwrap_err().code, "bad_resume");
        }
        for options in [
            LaunchOptions { model: Some("model".into()), ..Default::default() },
            LaunchOptions { effort: Some("high".into()), ..Default::default() },
            LaunchOptions { profile: Some("default".into()), ..Default::default() },
            LaunchOptions { permissions: Some("plan".into()), ..Default::default() },
            LaunchOptions { shared_cargo_target: true, ..Default::default() },
        ] {
            let err = resolve_program_launch("cloud", Some(CLOUD_RUN), &options, &no_env).unwrap_err();
            assert_eq!(err.code, "launch_unsupported");
        }
    }

    #[test]
    fn even_the_exact_link_cannot_authorize_assistant_input_to_cloud() {
        let session_id = format!("cloud-{CLOUD_RUN}");
        let mut s = SessionInfo {
            id: "hosted".into(), program: "cloud".into(), title: String::new(), cwd: String::new(),
            linked_session_id: Some(session_id.clone()), started_ms: 10, alive: true,
            exit_code: None, idle_ms: None, agents: vec![],
        };
        let owner = ExpectedOwner { session_id, run_id: None };
        assert!(!accepts_owner(&s, &owner));
        s.program = PROGRAM_CODEX.into();
        assert!(accepts_owner(&s, &owner));
    }

    #[test]
    fn unknown_programs_are_rejected_and_test_shell_needs_the_flag() {
        assert_eq!(resolve_program("powershell", &no_env).unwrap_err().code, "unknown_program");
        assert_eq!(resolve_program("C:\\Windows\\System32\\cmd.exe", &no_env).unwrap_err().code, "unknown_program");
        assert_eq!(resolve_program(PROGRAM_TEST_SHELL, &no_env).unwrap_err().code, "unknown_program");
        assert!(!programs(&no_env).iter().any(|p| p.id == PROGRAM_TEST_SHELL));

        let wrong_flag = |k: &str| (k == crate::terminal::ENV_ALLOW_TEST_SHELL).then(|| "true".to_string());
        assert!(resolve_program(PROGRAM_TEST_SHELL, &wrong_flag).is_err());

        let flag = |k: &str| match k {
            k if k == crate::terminal::ENV_ALLOW_TEST_SHELL => Some("1".to_string()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        };
        let shell = resolve_program(PROGRAM_TEST_SHELL, &flag).unwrap();
        #[cfg(windows)]
        assert_eq!(shell.argv, vec![OsString::from("C:\\Windows\\System32\\cmd.exe"), "/d".into(), "/q".into(), "/k".into()]);
        #[cfg(unix)]
        assert_eq!(shell.argv, vec![OsString::from("/bin/sh")], "the test shell is the POSIX shell, with no cmd.exe");
        assert!(shell.linked_session_id.is_none());
        assert!(programs(&flag).iter().any(|p| p.id == PROGRAM_TEST_SHELL && p.available));
    }

    #[test]
    fn gentle_shell_resolves_to_its_script_with_a_fresh_session_id() {
        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        let env = gentle_env(&dir);
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap_err().code, "program_missing");
        assert!(!programs(&env)[0].available);

        let script = install_gentle(&dir);
        let a = resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap();
        let b = resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap();
        let id = a.linked_session_id.clone().unwrap();
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
        assert_ne!(a.linked_session_id, b.linked_session_id);
        let mut want = cmd_prefix(&script);
        want.extend([OsString::from("--"), "--session-id".into(), id.into()]);
        assert_eq!(a.argv, want);
        assert!(programs(&env)[0].available);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn gentle_shell_is_found_on_the_path_before_the_user_bin_folder_and_nowhere_else() {
        let home = std::env::temp_dir().join(format!("radar-term-gs-{}", uuid::Uuid::new_v4()));
        let on_path = FakePath::of(&["gentle-shell"]);
        let with = |path: Option<String>, home: Option<&Path>| {
            let home = home.map(|h| h.to_string_lossy().to_string());
            move |k: &str| match k { "PATH" => path.clone(), "HOME" => home.clone(), _ => None }
        };
        // Nothing anywhere: not installed.
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &with(None, Some(&home))).unwrap_err().code, "program_missing");
        // ~/.local/bin/gentle-shell
        let user_bin = home.join(".local").join("bin");
        std::fs::create_dir_all(&user_bin).unwrap();
        std::fs::write(user_bin.join("gentle-shell"), "#!/bin/sh\n").unwrap();
        make_executable(&user_bin.join("gentle-shell"));
        let r = resolve_program(PROGRAM_GENTLE_SHELL, &with(None, Some(&home))).unwrap();
        assert_eq!(PathBuf::from(&r.argv[0]), user_bin.join("gentle-shell"));
        assert!(programs(&with(None, Some(&home)))[0].available);
        // The PATH wins when both exist.
        let env = with(Some(on_path.dir.to_string_lossy().to_string()), Some(&home));
        assert_eq!(PathBuf::from(&resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap().argv[0]), on_path.dir.join("gentle-shell"));
        // A launcher with no execute bit is not a program; a HOME that is not absolute is not searched.
        std::fs::set_permissions(user_bin.join("gentle-shell"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &with(None, Some(&home))).unwrap_err().code, "program_missing");
        assert!(!programs(&with(None, Some(&home)))[0].available);
        make_executable(&user_bin.join("gentle-shell"));
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &with(None, Some(Path::new(".")))).unwrap_err().code, "program_missing");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn cwd_must_be_an_existing_local_directory() {
        let local = |_: char| false;
        let dir = std::env::temp_dir().join(format!("radar-term-cwd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.txt");
        std::fs::write(&file, "x").unwrap();
        let dir_s = dir.to_string_lossy().to_string();

        assert_eq!(validate_cwd(&dir_s, &local).unwrap(), dir);
        for bad in [
            file.to_string_lossy().to_string(),
            dir.join("missing").to_string_lossy().to_string(),
            "\\\\server\\share\\x".to_string(),
            "//server/share/x".to_string(),
            format!("\\\\?\\{dir_s}"),
            "\\\\.\\PhysicalDrive0".to_string(),
            "\\??\\C:\\".to_string(),
            "C:relative".to_string(),
            "relative\\path".to_string(),
            "".to_string(),
            "C:\\NUL".to_string(),
        ] {
            assert_eq!(validate_cwd(&bad, &local).unwrap_err().code, "bad_cwd", "{bad:?} must be rejected");
        }
        assert!(validate_cwd(&dir_s, &|_| true).is_err(), "network drives are not local");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn cwd_must_be_an_existing_local_directory() {
        let local = |_: &Path| false;
        let dir = std::env::temp_dir().join(format!("radar-term-cwd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.txt");
        std::fs::write(&file, "x").unwrap();
        let dir_s = dir.to_string_lossy().to_string();

        assert_eq!(validate_cwd(&dir_s, &local).unwrap(), dir);
        assert_eq!(validate_cwd(&format!("{dir_s}/"), &local).unwrap(), PathBuf::from(format!("{dir_s}/")), "a trailing slash is the same folder");
        for bad in [
            file.to_string_lossy().to_string(),
            dir.join("missing").to_string_lossy().to_string(),
            "relative/path".to_string(),
            "./relative".to_string(),
            "~".to_string(),
            "C:\\Windows".to_string(),
            "\\\\server\\share\\x".to_string(),
            "".to_string(),
            format!("{dir_s}\0"),
            format!("/{}", "a".repeat(1024)),
        ] {
            assert_eq!(validate_cwd(&bad, &local).unwrap_err().code, "bad_cwd", "{bad:?} must be rejected");
        }
        assert!(validate_cwd(&dir_s, &|_| true).is_err(), "network file systems are not local");
        // The check is asked about the folder the caller named, and about nothing else.
        let asked = std::cell::RefCell::new(Vec::new());
        validate_cwd(&dir_s, &|p| { asked.borrow_mut().push(p.to_path_buf()); false }).unwrap();
        assert_eq!(*asked.borrow(), vec![dir.clone()]);
        asked.borrow_mut().clear();
        let _ = validate_cwd("relative/path", &|p| { asked.borrow_mut().push(p.to_path_buf()); false });
        assert!(asked.borrow().is_empty(), "a rejected spelling is never looked at on disk");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `target` (absolute) spelled relative to the current folder, with as many `..` as it takes to reach the root first.
    #[cfg(unix)]
    fn relative_to_cwd(target: &Path) -> PathBuf {
        let depth = std::env::current_dir().unwrap().components().count() - 1;
        let mut relative: PathBuf = std::iter::repeat("..").take(depth).collect();
        relative.extend(target.components().skip(1));
        relative
    }

    #[cfg(unix)]
    #[test]
    fn a_relative_spelling_of_a_folder_that_exists_is_never_a_working_folder() {
        let local = |_: &Path| false;
        let dir = std::env::temp_dir().join(format!("radar-term-cwd-rel-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let through_dots = relative_to_cwd(&dir);
        // Each of these names a real folder from the current one; only the leading `/` makes a spelling acceptable.
        for relative in [".", "./", "..", "src", "./src", "../", "~", through_dots.to_str().unwrap()] {
            assert_eq!(validate_cwd(relative, &local).unwrap_err().code, "bad_cwd", "{relative:?} must be rejected");
            if relative != "~" {
                assert!(std::fs::metadata(relative).is_ok_and(|m| m.is_dir()), "{relative:?} is a real folder here, so only its spelling is refused");
            }
        }
        assert_eq!(validate_cwd(&dir.to_string_lossy(), &local).unwrap(), dir, "the absolute spelling of the same folder is fine");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_relative_home_is_never_searched_even_when_it_really_holds_a_launcher_from_the_current_folder() {
        let home = std::env::temp_dir().join(format!("radar-term-gs-rel-{}", uuid::Uuid::new_v4()));
        let user_bin = home.join(".local").join("bin");
        std::fs::create_dir_all(&user_bin).unwrap();
        std::fs::write(user_bin.join("gentle-shell"), "#!/bin/sh\n").unwrap();
        make_executable(&user_bin.join("gentle-shell"));
        let relative_home = relative_to_cwd(&home);
        let launcher = relative_home.join(".local").join("bin").join("gentle-shell");
        assert!(!launcher.is_absolute() && is_runnable(&launcher), "the relative spelling reaches a runnable launcher from here");
        let with = |home: &Path| { let home = home.to_string_lossy().to_string(); move |k: &str| (k == "HOME").then(|| home.clone()) };
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &with(&relative_home)).unwrap_err().code, "program_missing");
        assert!(!programs(&with(&relative_home))[0].available);
        // The control: the same folder spelled absolutely is searched.
        assert_eq!(PathBuf::from(&resolve_program(PROGRAM_GENTLE_SHELL, &with(&home)).unwrap().argv[0]), user_bin.join("gentle-shell"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn host_info_is_written_atomically_and_read_back() {
        let dir = std::env::temp_dir().join(format!("radar-term-info-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host.json");
        assert!(read_host_info(&path).is_none());
        let info = HostInfo { pid: 7, port: 4242, token: "ab".repeat(32), version: PROTOCOL_VERSION };
        write_host_info(&path, &info).unwrap();
        write_host_info(&path, &info).unwrap(); // overwriting an existing file works too
        assert_eq!(read_host_info(&path).unwrap(), info);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file is left behind");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ---- CLI programs (claude, codex, opencode) and "resume" -------------------------------

    /// A scratch PATH directory holding fake shims, and an env closure that only sees it.
    struct FakePath {
        dir: PathBuf,
    }

    impl FakePath {
        /// A folder holding exactly the files named (runnable ones on Unix).
        fn new(files: &[&str]) -> FakePath {
            let dir = std::env::temp_dir().join(format!("radar-term-path-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            for f in files {
                std::fs::write(dir.join(f), if cfg!(windows) { "@echo off\r\n" } else { "#!/bin/sh\n" }).unwrap();
                make_executable(&dir.join(f));
            }
            FakePath { dir }
        }
        /// A folder holding these programs as this platform installs them (`shim`).
        fn of(programs: &[&str]) -> FakePath {
            let names: Vec<String> = programs.iter().map(|p| shim(p)).collect();
            FakePath::new(&names.iter().map(String::as_str).collect::<Vec<_>>())
        }
        fn all() -> FakePath {
            FakePath::of(&["claude", "codex", "opencode", "agy"])
        }
        fn env(&self) -> impl Fn(&str) -> Option<String> {
            #[cfg(windows)]
            let path = format!("\"{}\";relative\\bin;;C:\\definitely\\missing", self.dir.to_string_lossy());
            #[cfg(unix)]
            let path = format!("{}:relative/bin::/definitely/missing", self.dir.to_string_lossy());
            move |k: &str| match k {
                "PATH" => Some(path.clone()),
                "SystemRoot" => Some("C:\\Windows".to_string()),
                _ => None,
            }
        }
    }

    /// The file name of the program `name` as this platform installs it: `claude.exe` and `agy.exe`, an npm `.cmd` shim for
    /// `codex` and `opencode` on Windows, the bare name elsewhere.
    fn shim(name: &str) -> String {
        match (cfg!(windows), name) {
            (true, "claude" | "agy") => format!("{name}.exe"),
            (true, "codex" | "opencode") => format!("{name}.cmd"),
            _ => name.to_string(),
        }
    }

    #[cfg(unix)]
    fn make_executable(path: &Path) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    fn make_executable(_: &Path) {}

    /// A Gentle Shell install rooted at `dir`, as `gentle_env` finds it; returns its launcher.
    fn install_gentle(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        let script = dir.join("gentle-shell").join("bin").join("gentle-shell.cmd");
        #[cfg(unix)]
        let script = dir.join(".local").join("bin").join("gentle-shell");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, if cfg!(windows) { "@echo off\r\n" } else { "#!/bin/sh\n" }).unwrap();
        make_executable(&script);
        script
    }

    impl Drop for FakePath {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const RESUME_ID: &str = "0c9e8f3a-1b2d-4e5f-8a9b-123456789abc";

    /// What starts `script`: a `.cmd` shim goes through `cmd.exe /d /c` on Windows; on Unix nothing is in front of it.
    fn cmd_prefix(script: &Path) -> Vec<OsString> {
        if cfg!(windows) {
            vec![OsString::from("C:\\Windows\\System32\\cmd.exe"), "/d".into(), "/c".into(), script.into()]
        } else {
            vec![script.into()]
        }
    }

    #[test]
    fn resume_ids_accept_only_a_conservative_alphabet() {
        for ok in [RESUME_ID, "ses_0123456789abcdef", "abc12345", "a.b-c_d9", &"x".repeat(128)] {
            assert!(validate_resume_id(ok).is_ok(), "{ok:?} must be accepted");
        }
        for bad in [
            "", "short", "1234567", "has space1", "quo\"te1234", "it's12345", "a&b12345678", "a|b12345678", "a%PATH%1234",
            "a^b12345678", "a<b12345678", "a>b12345678", "a;b12345678", "a(b)12345678", "a$b12345678", "a`b12345678",
            "line\nbreak123", "line\rbreak123", "tab\there123", "nul\0byte1234", "a..b123456789", "..abcdefgh", "abcdefgh..",
            "--yolo-flag1", "-rf12345678", ".hidden12345", "ñandú123456", "C:\\path\\12345", "a/b/c/d/e/f/g", "../../etc/x1",
        ] {
            assert_eq!(validate_resume_id(bad).unwrap_err().code, "bad_resume", "{bad:?} must be rejected");
        }
        assert!(validate_resume_id(&"x".repeat(129)).is_err(), "too long");
    }

    #[test]
    fn cli_programs_are_available_only_when_found_on_the_path() {
        let none = FakePath::new(&[]);
        let list = programs(&none.env());
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["gentle-shell", "claude", "codex", "opencode", "agy", "shell"]);
        assert_eq!(
            list.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
            ["Gentle Shell", "Claude Code", "Codex", "OpenCode", "Antigravity CLI", "Consola"]
        );
        // The console is the machine's own shell, not something found on PATH.
        assert!(list.iter().filter(|p| p.id != "shell").all(|p| !p.available), "{list:?}");
        assert_eq!(resolve_program("claude", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("codex", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("opencode", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("agy", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("claude", &no_env).unwrap_err().code, "program_missing", "no PATH at all");

        let all = FakePath::all();
        let list = programs(&all.env());
        let state: Vec<(&str, bool, bool)> = list.iter().map(|p| (p.id.as_str(), p.available, p.can_resume)).collect();
        assert_eq!(
            state,
            [("gentle-shell", false, true), ("claude", true, true), ("codex", true, true), ("opencode", true, true), ("agy", true, true), ("shell", true, false)]
        );

        // A name that is not the fixed executable name does not count.
        let wrong = FakePath::new(&["claude.cmd", "codex.ps1", "opencode.txt", "claude-code.exe", "agy.ps1"]);
        assert!(programs(&wrong.env()).iter().filter(|p| p.id != "shell").all(|p| !p.available));
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_program_has_its_bare_name_and_needs_an_execute_bit() {
        // The Windows spellings are not programs on Unix.
        let windows = FakePath::new(&["claude.exe", "codex.exe", "codex.cmd", "opencode.cmd", "agy.exe"]);
        assert!(programs(&windows.env()).iter().filter(|p| p.id != "shell").all(|p| !p.available), "{:?}", programs(&windows.env()));
        assert_eq!(super::cli_executables("claude"), ["claude"]);
        assert_eq!(super::cli_executables("codex"), ["codex"]);
        assert_eq!(super::cli_executables("opencode"), ["opencode"]);
        assert_eq!(super::cli_executables("agy"), ["agy"]);
        // A file without the execute bit, a folder with the program's name and a missing PATH entry do not count.
        let fake = FakePath::of(&["claude", "codex"]);
        std::fs::set_permissions(fake.dir.join("claude"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::create_dir(fake.dir.join("opencode")).unwrap();
        let state = |id: &str| programs(&fake.env()).into_iter().find(|p| p.id == id).unwrap().available;
        assert!(!state("claude") && state("codex") && !state("opencode") && !state("agy"));
        assert_eq!(resolve_program("claude", &fake.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("opencode", &fake.env()).unwrap_err().code, "program_missing");
        // Any one of the three execute bits is enough, as it is for the shell.
        std::fs::set_permissions(fake.dir.join("claude"), std::fs::Permissions::from_mode(0o700)).unwrap();
        // The program list reuses a walk of the same `PATH` for a few seconds, so the changed folder is asked with another spelling.
        let changed = |k: &str| fake.env()(k).map(|value| if k == "PATH" { format!("{value}:/definitely/missing/too") } else { value });
        assert!(programs(&changed).into_iter().find(|p| p.id == "claude").unwrap().available);
        // No cmd.exe is ever in front of a program.
        assert_eq!(resolve_program("codex", &fake.env()).unwrap().argv, vec![OsString::from(fake.dir.join("codex"))]);
    }

    #[test]
    fn the_programs_json_carries_can_resume_in_camel_case() {
        let value = serde_json::to_value(ProgramInfo { id: "x".into(), label: "X".into(), available: true, can_resume: true }).unwrap();
        assert_eq!(value, serde_json::json!({ "id": "x", "label": "X", "available": true, "canResume": true }));
        // A host built before this field existed still parses (it is simply not resumable).
        let old: ProgramInfo = serde_json::from_str(r#"{"id":"x","label":"X","available":true}"#).unwrap();
        assert!(!old.can_resume);
    }

    #[test]
    fn new_claude_sessions_are_seeded_and_other_cli_launches_are_unchanged() {
        let fake = FakePath::all();
        let env = fake.env();
        let claude = resolve_program("claude", &env).unwrap();
        let session = claude.linked_session_id.as_deref().unwrap();
        assert_eq!(uuid::Uuid::parse_str(session).unwrap().get_version_num(), 4);
        assert_eq!(claude.argv, vec![OsString::from(fake.dir.join(shim("claude"))), "--session-id".into(), session.into()], ".exe runs directly with the advertised session");
        assert_ne!(claude.linked_session_id, resolve_program("claude", &env).unwrap().linked_session_id);
        let codex = resolve_program("codex", &env).unwrap();
        assert_eq!(codex.argv, cmd_prefix(&fake.dir.join(shim("codex"))), ".cmd runs through cmd.exe /d /c");
        assert!(codex.linked_session_id.is_none());
        let opencode = resolve_program("opencode", &env).unwrap();
        let mut mini = cmd_prefix(&fake.dir.join(shim("opencode")));
        mini.push("mini".into());
        assert_eq!(opencode.argv, mini);
        assert!(opencode.linked_session_id.is_none());
        let agy = resolve_program("agy", &env).unwrap();
        assert_eq!(agy.argv, vec![OsString::from(fake.dir.join(shim("agy")))]);
        assert!(agy.linked_session_id.is_none());
    }

    #[test]
    fn cli_argv_with_resume_uses_each_programs_own_flag_and_links_the_session() {
        let fake = FakePath::all();
        let env = fake.env();
        let r = resolve_program_resume("claude", Some(RESUME_ID), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("claude"))), "--resume".into(), RESUME_ID.into()]);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));

        let r = resolve_program_resume("codex", Some(RESUME_ID), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join(shim("codex")));
        want.extend([OsString::from("resume"), RESUME_ID.into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));

        let r = resolve_program_resume("opencode", Some("ses_0123456789abcdef"), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join(shim("opencode")));
        want.extend([OsString::from("--session"), "ses_0123456789abcdef".into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some("ses_0123456789abcdef"));

        let agy_sid = format!("agy:{RESUME_ID}");
        let r = resolve_program_resume("agy", Some(&agy_sid), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("agy"))), "--conversation".into(), RESUME_ID.into()]);
        assert_eq!(r.linked_session_id.as_deref(), Some(agy_sid.as_str()));

        // `None` is exactly the plain resolver.
        assert_eq!(resolve_program_resume("codex", None, &env).unwrap(), resolve_program("codex", &env).unwrap());
    }

    #[test]
    fn gentle_shell_resume_reuses_the_session_id_flag_with_the_given_id() {
        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        let script = install_gentle(&dir);
        let env = gentle_env(&dir);
        let r = resolve_program_resume(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend([OsString::from("--"), "--session-id".into(), RESUME_ID.into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The environment of a machine whose Gentle Shell and AETHER folders are under `dir`: `%LOCALAPPDATA%` on Windows, the
    /// home folder on Unix (no XDG variable, no `PATH`).
    fn gentle_env(dir: &std::path::Path) -> impl Fn(&str) -> Option<String> {
        let base = dir.to_string_lossy().to_string();
        move |k: &str| match k {
            "LOCALAPPDATA" if cfg!(windows) => Some(base.clone()),
            "HOME" if cfg!(unix) => Some(base.clone()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        }
    }

    fn opts(model: Option<&str>, effort: Option<&str>) -> LaunchOptions {
        LaunchOptions { model: model.map(str::to_string), effort: effort.map(str::to_string), profile: None, ..LaunchOptions::default() }
    }

    #[test]
    fn a_model_and_an_effort_reach_each_programs_own_flags() {
        let fake = FakePath::all();
        let env = fake.env();
        let r = resolve_program_launch("claude", None, &opts(Some("claude-opus-5-5"), Some("high")), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("claude"))), "--session-id".into(), r.linked_session_id.as_ref().unwrap().into(), "--model".into(), "claude-opus-5-5".into(), "--effort".into(), "high".into()]);

        let r = resolve_program_launch("codex", None, &opts(Some("gpt-6-astra"), Some("xhigh")), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join(shim("codex")));
        want.extend(["-m", "gpt-6-astra", "-c", "model_reasoning_effort=xhigh"].map(OsString::from));
        assert_eq!(r.argv, want);

        // AGY carries its effort in the model id, so the model alone is what it takes.
        let r = resolve_program_launch("agy", None, &opts(Some("gemini-4-hydrogen-high"), None), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("agy"))), "--model".into(), "gemini-4-hydrogen-high".into()]);

        // Claude Code takes ultracode on the same flag.
        let r = resolve_program_launch("claude", None, &opts(Some("claude-opus-5-6"), Some("ultracode")), &env).unwrap();
        assert!(r.argv.ends_with(&["--model", "claude-opus-5-6", "--effort", "ultracode"].map(OsString::from)), "{:?}", r.argv);

        // Only an effort is as valid as only a model.
        let r = resolve_program_launch("claude", None, &opts(None, Some("low")), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("claude"))), "--session-id".into(), r.linked_session_id.as_ref().unwrap().into(), "--effort".into(), "low".into()]);
    }

    #[test]
    fn ultracode_uses_one_effort_flag_and_an_explicit_child_level_only_when_chosen() {
        let fake = FakePath::all();
        let env = fake.env();
        for level in [None, Some("low"), Some("max"), Some("ultracode")] {
            let options = LaunchOptions { mode: Some(LaunchMode::Ultracode), ..opts(Some("claude-opus-5-6"), level) };
            let resolved = resolve_program_launch("claude", None, &options, &env).unwrap();
            assert_eq!(resolved.argv[3..], ["--model", "claude-opus-5-6", "--effort", "ultracode"].map(OsString::from));
            if let Some(level) = level.filter(|s| *s != "ultracode") {
                assert_eq!(resolved.env, vec![(OsString::from("CLAUDE_CODE_EFFORT_LEVEL"), OsString::from(level))]);
            } else {
                assert!(resolved.env.is_empty());
            }
        }
        let normal = resolve_program_launch("claude", None, &opts(None, Some("low")), &env).unwrap();
        assert!(normal.env.is_empty());
        let swarm = LaunchOptions { mode: Some(LaunchMode::Swarm), ..opts(Some("claude-opus-5-5-low"), None) };
        let agy = resolve_program_launch("agy", None, &swarm, &env).unwrap();
        assert_eq!(agy.argv[1..], ["--model", "claude-opus-5-5-low"].map(OsString::from));
        assert!(agy.env.is_empty());
        assert_eq!(resolve_program_launch("claude", None, &swarm, &env).unwrap_err(), TermError::launch_unsupported());
    }

    #[cfg(windows)]
    #[test]
    fn agy_cmd_keeps_the_model_effort_and_leaves_swarm_out_of_the_command_line() {
        let fake = FakePath::new(&["agy.cmd"]);
        let model = "gemini-4-hydrogen-xhigh";
        let options = LaunchOptions { mode: Some(LaunchMode::Swarm), ..opts(Some(model), None) };
        let resolved = resolve_program_launch("agy", None, &options, &fake.env()).unwrap();
        let mut expected = cmd_prefix(&fake.dir.join("agy.cmd"));
        expected.extend(["--model", model].map(OsString::from));
        assert_eq!(resolved.argv, expected, "/swarm goes only in the first task");
        assert!(resolved.env.is_empty());
    }

    #[test]
    fn only_the_ultracode_mode_and_validated_levels_reach_the_host() {
        let request = |mode, level| LaunchOptions::from_request(&serde_json::json!({"mode":mode,"effort":level}));
        for mode in ["swarm", "ultracode --other", "unknown"] {
            assert_eq!(request(mode, "high").unwrap_err(), TermError::bad_request());
        }
        let options = request("ultracode", "low").unwrap();
        assert_eq!(options.mode, Some(LaunchMode::Ultracode));
        assert_eq!(resolve_program_launch("agy", None, &options, &no_env).unwrap_err(), TermError::launch_unsupported());
        let invalid = request("ultracode", "low\nOTHER=1").unwrap();
        assert_eq!(resolve_program_launch("claude", None, &invalid, &no_env).unwrap_err(), TermError::bad_launch());
    }

    #[test]
    fn opencode_uses_mini_for_new_tasks_and_for_explicit_models() {
        let fake = FakePath::of(&["opencode"]);
        let env = fake.env();
        for resume in [None, Some("ses_0123456789abcdef")] {
            for model in [None, Some("opencode/deepseek-v4.1-flash-free")] {
                let r = resolve_program_launch("opencode", resume, &opts(model, None), &env).unwrap();
                let mut want = cmd_prefix(&fake.dir.join(shim("opencode")));
                if resume.is_none() || model.is_some() { want.push("mini".into()); }
                if let Some(id) = resume { want.extend(["--session", id].map(OsString::from)); }
                if let Some(id) = model { want.extend(["--model", id].map(OsString::from)); }
                assert_eq!(r.argv, want, "resume={resume:?}, model={model:?}");
                assert_eq!(r.linked_session_id.as_deref(), resume);
                assert!(r.env.is_empty() && r.handoff.is_none());
            }
        }
    }

    #[test]
    fn a_resumed_session_keeps_its_permission_mode_and_no_other_start_takes_one() {
        let fake = FakePath::of(&["claude", "codex", "opencode"]);
        let env = fake.env();
        let with = |mode: &str| LaunchOptions { permissions: Some(mode.into()), ..LaunchOptions::default() };
        let args = |program: &str, mode: &str| resolve_program_launch(program, Some(RESUME_ID), &with(mode), &env)
            .map(|r| r.argv.iter().map(|a| a.to_string_lossy().into_owned()).skip_while(|a| a != RESUME_ID).skip(1).collect::<Vec<_>>());
        for mode in CLAUDE_PERMISSIONS { assert_eq!(args("claude", mode).unwrap(), ["--permission-mode", mode]); }
        assert_eq!(args("codex", "never/danger-full-access").unwrap(), ["--ask-for-approval", "never", "--sandbox", "danger-full-access"]);
        // Only a listed value, whole: nothing else reaches a command line.
        for bad in ["", "default", "bypasspermissions", "plan --dangerously-skip-permissions", "never/danger-full-access"] { assert_eq!(args("claude", bad).unwrap_err().code, "bad_launch", "{bad}"); }
        for bad in ["never", "never/", "always/read-only", "never/read-only/x", "plan"] { assert_eq!(args("codex", bad).unwrap_err().code, "bad_launch", "{bad}"); }
        assert_eq!(args("opencode", "plan").unwrap_err().code, "launch_unsupported");
        assert_eq!(resolve_program_launch("claude", None, &with("bypassPermissions"), &env).unwrap_err().code, "launch_unsupported", "a new session takes the user's own settings");
        assert!(!with("plan").is_empty());
        assert_eq!(LaunchOptions::from_request(&serde_json::json!({"permissions": "plan"})).unwrap(), with("plan"));
        // A model's proposal cannot carry one.
        assert!(serde_json::from_str::<LaunchOptions>(r#"{"permissions":"bypassPermissions"}"#).map_or(true, |o| o.permissions.is_none()));
    }

    #[test]
    fn a_model_follows_the_resume_flags_and_gentle_shell_gets_pi_flags() {
        let fake = FakePath::of(&["claude"]);
        let r = resolve_program_launch("claude", Some(RESUME_ID), &opts(Some("claude-sonnet-5-5"), None), &fake.env()).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join(shim("claude"))), "--resume".into(), RESUME_ID.into(), "--model".into(), "claude-sonnet-5-5".into()]);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));

        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        let script = install_gentle(&dir);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &opts(Some("claude-bridge/claude-opus-5-5"), Some("medium")), &gentle_env(&dir)).unwrap();
        let mut want = cmd_prefix(&script);
        // The extension goes before the model flags: it is what keeps the session on that model (see the handoff test below).
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "claude-bridge/claude-opus-5-5", "--thinking", "medium"].map(OsString::from));
        assert_eq!(r.argv, want);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launch_options_are_read_from_a_host_request_and_only_text_counts() {
        use serde_json::json;
        assert_eq!(LaunchOptions::from_request(&json!({"program": "claude"})).unwrap(), LaunchOptions::default());
        assert_eq!(LaunchOptions::from_request(&json!({"model": null, "effort": null})).unwrap(), LaunchOptions::default());
        assert_eq!(LaunchOptions::from_request(&json!({"model": "m", "effort": "low"})).unwrap(), opts(Some("m"), Some("low")));
        for bad in [json!({"model": 5}), json!({"effort": ["low"]}), json!({"model": {"a": 1}})] {
            assert_eq!(LaunchOptions::from_request(&bad).unwrap_err().code, "bad_request", "{bad}");
        }
    }

    #[test]
    fn no_options_is_exactly_the_plain_resolver() {
        let fake = FakePath::of(&["claude", "codex"]);
        let env = fake.env();
        for program in ["claude", "codex"] {
            let mut explicit = resolve_program_launch(program, None, &LaunchOptions::default(), &env).unwrap();
            let plain = resolve_program(program, &env).unwrap();
            if program == "claude" {
                let id = explicit.linked_session_id.as_ref().unwrap();
                assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 4);
                assert_eq!(explicit.argv[2], OsString::from(id));
                // Each call is a new launch, but default options add no flags.
                explicit.argv[2] = plain.argv[2].clone();
                explicit.linked_session_id = plain.linked_session_id.clone();
            }
            assert_eq!(explicit, plain);
            assert_eq!(resolve_program_launch(program, Some(RESUME_ID), &LaunchOptions::default(), &env).unwrap(), resolve_program_resume(program, Some(RESUME_ID), &env).unwrap());
        }
    }

    #[test]
    fn an_unsafe_model_or_effort_never_reaches_an_argv() {
        let fake = FakePath::of(&["claude", "codex", "opencode"]);
        let env = fake.env();
        for program in ["claude", "codex", "opencode", PROGRAM_GENTLE_SHELL] {
            for bad in ["", "--dangerously-skip-permissions", "-m", ".hidden", "a b", "x&calc.exe", "x|whoami", "%COMSPEC%", "a^b", "q\"q", "m\r\nx", "../x", &"y".repeat(101)] {
                let err = resolve_program_launch(program, None, &opts(Some(bad), None), &env).unwrap_err();
                assert_eq!(err.code, "bad_launch", "{program} / model {bad:?}");
            }
            for bad in ["", "HIGH", "high;calc", "--max", "o k", "q\"q", "high&calc", "../x", "a..b", &"y".repeat(65)] {
                let err = resolve_program_launch(program, None, &opts(None, Some(bad)), &env).unwrap_err();
                assert_eq!(err.code, "bad_launch", "{program} / effort {bad:?}");
            }
        }
        // Validation comes before the executable is looked up, as it does for the resume id.
        assert_eq!(resolve_program_launch("claude", None, &opts(Some("--x"), None), &no_env).unwrap_err().code, "bad_launch");
    }

    #[test]
    fn a_discovered_effort_reaches_each_programs_flags_without_a_fixed_level_list() {
        let fake = FakePath::all();
        let env = fake.env();
        let r = resolve_program_launch("codex", None, &opts(Some("gpt-6.3-astra"), Some("persistent")), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join(shim("codex")));
        want.extend(["-m", "gpt-6.3-astra", "-c", "model_reasoning_effort=persistent"].map(OsString::from));
        assert_eq!(r.argv, want);
        assert!(validate_effort("persistent").is_ok() && validate_effort("off").is_ok() && validate_effort("ultra-high").is_ok());
        assert!(validate_effort("Ultra").is_err() && validate_effort("persistent;calc").is_err());
        let claude = resolve_program_launch("claude", None, &opts(None, Some("persistent")), &env).unwrap();
        assert!(claude.argv.windows(2).any(|w| w == [OsString::from("--effort"), OsString::from("persistent")]));
        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        install_gentle(&dir);
        let gentle = resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &opts(Some("openai/gpt-6-astra"), Some("off")), &gentle_env(&dir)).unwrap();
        assert!(gentle.argv.windows(2).any(|w| w == [OsString::from("--thinking"), OsString::from("off")]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_that_cannot_take_the_choice_says_so_instead_of_ignoring_it() {
        let fake = FakePath::of(&["opencode", "agy"]);
        let env = fake.env();
        assert_eq!(resolve_program_launch("opencode", None, &opts(None, Some("high")), &env).unwrap_err().code, "launch_unsupported");
        assert_eq!(resolve_program_launch("agy", None, &opts(None, Some("high")), &env).unwrap_err().code, "launch_unsupported");
        let flag = |k: &str| match k {
            k if k == crate::terminal::ENV_ALLOW_TEST_SHELL => Some("1".to_string()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        };
        assert_eq!(resolve_program_launch(PROGRAM_TEST_SHELL, None, &opts(Some("m"), None), &flag).unwrap_err().code, "launch_unsupported");
        assert_eq!(resolve_program_launch(super::super::console::PROGRAM_SHELL, None, &opts(Some("m"), None), &flag).unwrap_err().code, "launch_unsupported");
        assert_eq!(resolve_program_launch("powershell", None, &opts(Some("m"), None), &flag).unwrap_err().code, "unknown_program");
    }

    fn profile_opts(profile: &str, model: Option<&str>, effort: Option<&str>) -> LaunchOptions {
        LaunchOptions { profile: Some(profile.to_string()), ..opts(model, effort) }
    }

    /// A Gentle Shell install whose `profiles.json` is `profiles`; returns the dir, the launcher path and the env.
    fn gentle_with_profiles(profiles: &str) -> (PathBuf, PathBuf, impl Fn(&str) -> Option<String>) {
        let dir = std::env::temp_dir().join(format!("radar-term-prof-{}", uuid::Uuid::new_v4()));
        let script = install_gentle(&dir);
        let file = profiles_file_of(&dir);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, profiles).unwrap();
        let env = gentle_env(&dir);
        (dir, script, env)
    }

    /// Where Gentle Shell keeps `profiles.json` for an install rooted at `dir`.
    fn profiles_file_of(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        return dir.join("gentle-shell").join("config").join("gentle-ai").join("profiles.json");
        #[cfg(unix)]
        return dir.join(".config").join("gentle-shell").join("gentle-ai").join("profiles.json");
    }

    /// The folder AETHER keeps its own Gentle Shell files in (the extension, the handoffs) for an install rooted at `dir`.
    fn aether_dir_of(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        return dir.join("agent-radar");
        #[cfg(unix)]
        return dir.join(".local").join("state").join("aether");
    }

    const PROFILES: &str = r#"{"active":"x","profiles":{
        "work":{"orchestrator":{"model":"claude-bridge/claude-opus-5-5","thinking":"medium"}},
        "nothink":{"orchestrator":{"model":"opencode/beam-free"}},
        "noorch":{"gentle-ai-worker":{"model":"a/b"}},
        "evil":{"orchestrator":{"model":"--dangerous","thinking":"medium"}},
        "evilthink":{"orchestrator":{"model":"a/b","thinking":"x&calc"}}}}"#;

    /// Where the resolver says AETHER's extension lives for an install rooted at `dir`.
    fn extension_of(dir: &Path) -> OsString {
        aether_dir_of(dir).join("gentle-shell").join("aether-profile.ts").into()
    }

    #[test]
    fn a_gentle_shell_profile_becomes_the_extension_and_the_model_and_thinking_flags_after_the_session_id() {
        let (dir, script, env) = gentle_with_profiles(PROFILES);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &profile_opts("work", None, None), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "claude-bridge/claude-opus-5-5", "--thinking", "medium"].map(OsString::from));
        assert_eq!(r.argv, want);
        assert_eq!(r.handoff, Some(LaunchHandoff { session_id: RESUME_ID.to_string(), profile: Some("work".to_string()),
            model: Some("claude-bridge/claude-opus-5-5".to_string()), effort: Some("medium".to_string()) }));
        // A profile without thinking passes only the model.
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &profile_opts("nothink", None, None), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "opencode/beam-free"].map(OsString::from));
        assert_eq!(r.argv, want);
        // Resolving is pure: neither the extension nor a handoff is written.
        assert!(!aether_dir_of(&dir).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_profile_launch_hands_the_fresh_session_id_to_the_extension() {
        let (dir, _, env) = gentle_with_profiles(PROFILES);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &profile_opts("work", None, None), &env).unwrap();
        let session = r.linked_session_id.clone().unwrap();
        assert_eq!(r.handoff.as_ref().map(|h| (h.session_id.as_str(), h.profile.as_deref())), Some((session.as_str(), Some("work"))));
        let at = r.argv.iter().position(|a| a == "--session-id").unwrap();
        assert_eq!(r.argv[at + 1], OsString::from(&session));
        assert_eq!(r.argv[at + 2], OsString::from("-e"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_gentle_shell_model_without_a_profile_also_loads_the_extension_and_hands_over_the_model() {
        // Regression: Gentle Shell 4.9.0+ replaces `--model/--thinking` with its active profile's orchestrator at the session's
        // start, so a model-only launch ran on another model. The extension needs the approved model to put it back.
        let (dir, script, env) = gentle_with_profiles(PROFILES);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &opts(Some("openai/gpt-6-astra"), Some("high")), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "openai/gpt-6-astra", "--thinking", "high"].map(OsString::from));
        assert_eq!(r.argv, want);
        assert_eq!(r.handoff, Some(LaunchHandoff { session_id: RESUME_ID.to_string(), profile: None,
            model: Some("openai/gpt-6-astra".to_string()), effort: Some("high".to_string()) }));
        // A model chosen over a profile is the one handed over, in the form Gentle Shell's catalog uses.
        let both = resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &profile_opts("work", Some("antigravity-bridge/gemini-4-neon"), Some("low")), &env).unwrap();
        let handoff = both.handoff.unwrap();
        assert_eq!((handoff.profile.as_deref(), handoff.model.as_deref(), handoff.effort.as_deref()), (Some("work"), Some("antigravity/gemini-4-neon"), Some("low")));
        // No choice at all: Gentle Shell's own defaults apply and nothing of AETHER's is loaded.
        let plain = resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap();
        assert!(!plain.argv.iter().any(|a| a == "-e") && plain.handoff.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_location_cmd_could_misparse_refuses_the_profile_launch_but_not_a_plain_one() {
        let dir = std::env::temp_dir().join(format!("radar-term&prof-{}", uuid::Uuid::new_v4()));
        install_gentle(&dir);
        let file = profiles_file_of(&dir);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, PROFILES).unwrap();
        let env = gentle_env(&dir);
        let err = resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &profile_opts("work", None, None), &env).unwrap_err();
        assert_eq!(err.code, "extension_unavailable");
        assert!(resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &opts(None, None), &env).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_location_with_shell_characters_is_one_argv_element_and_launches_with_a_profile() {
        // Nothing parses the line on Unix (no cmd.exe), so `&`, a space, a quote or a `$` in the folder are ordinary characters.
        let dir = std::env::temp_dir().join(format!("radar-term&prof 'q' $HOME-{}", uuid::Uuid::new_v4()));
        let script = install_gentle(&dir);
        let file = profiles_file_of(&dir);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, PROFILES).unwrap();
        let env = gentle_env(&dir);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &profile_opts("work", None, None), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "claude-bridge/claude-opus-5-5", "--thinking", "medium"].map(OsString::from));
        assert_eq!(r.argv, want);
        assert!(resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &opts(None, None), &env).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_explicit_model_or_effort_wins_over_the_profiles() {
        let (dir, script, env) = gentle_with_profiles(PROFILES);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &profile_opts("work", Some("openai/gpt-6-astra"), None), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "openai/gpt-6-astra", "--thinking", "medium"].map(OsString::from));
        assert_eq!(r.argv, want);
        let r = resolve_program_launch(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &profile_opts("work", None, Some("high")), &env).unwrap();
        let mut want = cmd_prefix(&script);
        want.extend(["--", "--session-id", RESUME_ID, "-e"].map(OsString::from));
        want.extend([extension_of(&dir)]);
        want.extend(["--model", "claude-bridge/claude-opus-5-5", "--thinking", "high"].map(OsString::from));
        assert_eq!(r.argv, want);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_profile_that_is_unknown_unsafe_or_malformed_never_reaches_argv() {
        let (dir, _, env) = gentle_with_profiles(PROFILES);
        let code = |name: &str| resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &profile_opts(name, None, None), &env).unwrap_err();
        assert_eq!(code("missing"), TermError::unknown_profile());
        assert_eq!(code("noorch").code, "unknown_profile");
        assert_eq!(code("--x").code, "bad_launch");
        assert_eq!(code("a b").code, "bad_launch");
        // A model or thinking level in the file goes through the same checks as one typed by the caller.
        assert_eq!(code("evil").code, "bad_launch");
        assert_eq!(code("evilthink").code, "bad_launch");
        std::fs::remove_dir_all(&dir).unwrap();
        // No usable profiles file: the profile does not exist.
        let (dir, _, env) = gentle_with_profiles("not json");
        assert_eq!(resolve_program_launch(PROGRAM_GENTLE_SHELL, None, &profile_opts("work", None, None), &env).unwrap_err().code, "unknown_profile");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_profile_is_refused_for_every_program_but_gentle_shell() {
        let fake = FakePath::all();
        let env = fake.env();
        for program in ["claude", "codex", "opencode", "agy"] {
            assert_eq!(resolve_program_launch(program, None, &profile_opts("work", None, None), &env).unwrap_err().code, "launch_unsupported", "{program}");
        }
    }

    #[test]
    fn a_profile_is_read_from_a_host_request_and_only_text_counts() {
        use serde_json::json;
        let got = LaunchOptions::from_request(&json!({"profile": "work"})).unwrap();
        assert_eq!(got, profile_opts("work", None, None));
        assert!(!got.is_empty());
        assert_eq!(LaunchOptions::from_request(&json!({"profile": null})).unwrap(), LaunchOptions::default());
        assert_eq!(LaunchOptions::from_request(&json!({"profile": 3})).unwrap_err().code, "bad_request");
    }

    #[test]
    fn a_bad_resume_id_never_reaches_an_argv_for_any_program() {
        let fake = FakePath::of(&["claude", "codex", "opencode"]);
        let env = fake.env();
        for program in ["claude", "codex", "opencode", PROGRAM_GENTLE_SHELL] {
            for bad in ["", "abc", "a b c d e f g h", "x&calc.exe&y12", "x|whoami|y12", "%COMSPEC%12345", "a^&b12345678", "id\r\nx12345678",
                        "--dangerously-skip-permissions", "-c12345678", "ok12345..ok", &"y".repeat(129)] {
                let err = resolve_program_resume(program, Some(bad), &env).unwrap_err();
                assert_eq!(err.code, "bad_resume", "{program} / {bad:?}");
            }
        }
        // Validation happens before the executable is looked up, so even a missing program says "bad id".
        assert_eq!(resolve_program_resume("claude", Some("bad id"), &no_env).unwrap_err().code, "bad_resume");
    }

    #[test]
    fn resume_is_refused_for_programs_that_cannot_resume_and_unknown_ones_stay_unknown() {
        let flag = |k: &str| match k {
            k if k == crate::terminal::ENV_ALLOW_TEST_SHELL => Some("1".to_string()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        };
        assert_eq!(resolve_program_resume(PROGRAM_TEST_SHELL, Some(RESUME_ID), &flag).unwrap_err().code, "resume_unsupported");
        assert!(resolve_program_resume(PROGRAM_TEST_SHELL, None, &flag).is_ok());
        assert_eq!(resolve_program_resume("powershell", Some(RESUME_ID), &flag).unwrap_err().code, "unknown_program");
        assert_eq!(resolve_program_resume("claude.exe", Some(RESUME_ID), &flag).unwrap_err().code, "unknown_program");
        assert_eq!(resolve_program_resume("C:\\Windows\\System32\\cmd.exe", None, &flag).unwrap_err().code, "unknown_program");
    }

    #[cfg(unix)]
    #[test]
    fn only_absolute_path_entries_are_searched() {
        let env = |k: &str| (k == "PATH").then(|| ".:bin::\"/quoted\":/usr/local/bin:~/bin:relative/x:/opt/my tools:/usr/local/bin:$HOME/bin".to_string());
        assert_eq!(
            path_dirs(&env),
            vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/opt/my tools"), PathBuf::from("/usr/local/bin")],
            "the working directory, empty, relative, quoted and unexpanded entries are never searched; spaces are fine"
        );
        assert!(path_dirs(&no_env).is_empty());
        // The Windows separator is an ordinary character on Unix, not a second list.
        let semicolons = |k: &str| (k == "PATH").then(|| "/a;/b".to_string());
        assert_eq!(path_dirs(&semicolons), vec![PathBuf::from("/a;/b")]);
    }

    #[cfg(windows)]
    #[test]
    fn only_absolute_local_path_entries_are_searched() {
        let env = |k: &str| (k == "PATH").then(|| ".;bin;\"C:\\tools\";;  C:\\Users\\me\\bin  ;\\\\server\\share;D:rel;//x/y;C:\\tools".to_string());
        assert_eq!(path_dirs(&env), vec![PathBuf::from("C:\\tools"), PathBuf::from("C:\\Users\\me\\bin"), PathBuf::from("C:\\tools")]);
        assert!(path_dirs(&no_env).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn directories_with_shell_characters_are_searched_like_any_other() {
        // No cmd.exe is involved, so `&` is not special; the program is started by its path, never through a shell.
        let base = std::env::temp_dir().join(format!("radar-term-amp-{}", uuid::Uuid::new_v4()));
        for name in ["a&b", "Program Files", "it's $HOME"] {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("codex"), "#!/bin/sh\n").unwrap();
            make_executable(&dir.join("codex"));
            let path = dir.to_string_lossy().to_string();
            let env = move |k: &str| (k == "PATH").then(|| path.clone());
            assert_eq!(resolve_program("codex", &env).unwrap().argv, vec![OsString::from(dir.join("codex"))], "{name}");
            assert!(programs(&env).iter().any(|p| p.id == "codex" && p.available));
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn shim_directories_with_cmd_metacharacters_are_skipped_but_spaces_are_fine() {
        let base = std::env::temp_dir().join(format!("radar-term-amp-{}", uuid::Uuid::new_v4()));
        let odd = base.join("a&b");
        std::fs::create_dir_all(&odd).unwrap();
        std::fs::write(odd.join("codex.cmd"), "@echo off\r\n").unwrap();
        let path = odd.to_string_lossy().to_string();
        let env = move |k: &str| (k == "PATH").then(|| path.clone());
        assert_eq!(resolve_program("codex", &env).unwrap_err().code, "program_missing");
        assert!(!programs(&env).iter().any(|p| p.id == "codex" && p.available));

        let spaced = base.join("Program Files");
        std::fs::create_dir_all(&spaced).unwrap();
        std::fs::write(spaced.join("codex.cmd"), "@echo off\r\n").unwrap();
        let path = spaced.to_string_lossy().to_string();
        let env = move |k: &str| (k == "PATH").then(|| path.clone());
        assert_eq!(PathBuf::from(&resolve_program("codex", &env).unwrap().argv[3]), spaced.join("codex.cmd"));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_first_path_directory_with_a_runnable_program_wins() {
        let first = FakePath::new(&["codex"]);
        let second = FakePath::new(&["codex"]);
        let both = format!("{}:{}", first.dir.to_string_lossy(), second.dir.to_string_lossy());
        let env = move |k: &str| (k == "PATH").then(|| both.clone());
        assert_eq!(resolve_program("codex", &env).unwrap().argv, vec![OsString::from(first.dir.join("codex"))]);
        // A copy that cannot run does not hide the one behind it.
        std::fs::set_permissions(first.dir.join("codex"), std::fs::Permissions::from_mode(0o644)).unwrap();
        let both = format!("{}:{}", first.dir.to_string_lossy(), second.dir.to_string_lossy());
        let env = move |k: &str| (k == "PATH").then(|| both.clone());
        assert_eq!(resolve_program("codex", &env).unwrap().argv, vec![OsString::from(second.dir.join("codex"))]);
    }

    #[cfg(windows)]
    #[test]
    fn the_first_path_directory_wins_and_exe_beats_cmd_inside_one_directory() {
        let first = FakePath::new(&["codex.cmd"]);
        let second = FakePath::new(&["codex.exe", "codex.cmd"]);
        let both = format!("{};{}", first.dir.to_string_lossy(), second.dir.to_string_lossy());
        let env = move |k: &str| (k == "PATH").then(|| both.clone());
        assert_eq!(PathBuf::from(&resolve_program("codex", &env).unwrap().argv[3]), first.dir.join("codex.cmd"));
        let only_second = second.env();
        assert_eq!(resolve_program("codex", &only_second).unwrap().argv, vec![OsString::from(second.dir.join("codex.exe"))]);
    }
}
