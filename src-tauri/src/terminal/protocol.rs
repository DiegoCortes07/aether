//! Pure pieces of the terminal-host protocol: framing limits, the host state file,
//! the program allowlist, working-directory validation, scrollback and text tails.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

/// Largest accepted protocol frame (one JSON line), in bytes.
pub const MAX_FRAME: usize = 1024 * 1024;
/// Largest number of sessions whose process is still running.
pub const MAX_LIVE_SESSIONS: usize = 8;
/// Exited sessions kept for their scrollback until forgotten; the oldest go first.
pub const MAX_EXITED_SESSIONS: usize = 16;
/// Raw scrollback kept per session, in bytes.
pub const SCROLLBACK_BYTES: usize = 1024 * 1024;
/// Largest `tail` request, in lines.
pub const MAX_TAIL_LINES: usize = 400;
/// Output is coalesced into frames of at most this many bytes...
pub const OUTPUT_CHUNK: usize = 64 * 1024;
/// ...or this many milliseconds, whichever comes first.
pub const OUTPUT_INTERVAL_MS: u64 = 16;
/// Protocol version written to `host.json` and returned by `hello`.
pub const PROTOCOL_VERSION: u32 = 1;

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
    pub fn exited() -> Self { Self::new("exited", "La terminal ya finalizó") }
    pub fn alive() -> Self { Self::new("alive", "La terminal sigue en ejecución") }
    pub fn busy() -> Self { Self::new("busy", "Todavía hay terminales en ejecución") }
    pub fn io() -> Self { Self::new("io", "La terminal no aceptó la solicitud") }
    pub fn unavailable() -> Self { Self::new("unavailable", "No se pudo iniciar el host de terminales") }
    pub fn timeout() -> Self { Self::new("timeout", "El host de terminales no respondió a tiempo") }
    pub fn disconnected() -> Self { Self::new("disconnected", "Se perdió la conexión con el host de terminales") }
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

/// Writes through a temporary file and a rename so readers never see half a file.
pub fn write_host_info(path: &Path, info: &HostInfo) -> io::Result<()> {
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(info)?)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e
    })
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
    /// Agents started from a console (`shell`), newest last. Empty for every other program.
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
        self.buf.iter().copied().collect()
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

/// The last `n` lines of plain text. Runs of blank lines (ConPTY repaints produce many)
/// collapse into one, and trailing blank lines are dropped.
pub fn tail_lines(data: &[u8], n: usize) -> Vec<String> {
    let mut lines = strip_ansi(data);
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

/// Longest and shortest session id accepted by `resume`.
const RESUME_ID_MIN: usize = 8;
const RESUME_ID_MAX: usize = 128;

/// A resolved allowlist entry: the exact argv the host starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProgram {
    pub argv: Vec<OsString>,
    pub linked_session_id: Option<String>,
}

/// A third-party CLI the host may start: fixed id, label and executable names. The user
/// never supplies any of these; the executable is looked up on the host's own `PATH`.
struct CliProgram {
    id: &'static str,
    label: &'static str,
    /// Candidate file names, in preference order, searched in every `PATH` directory.
    executables: &'static [&'static str],
}

const CLI_PROGRAMS: [CliProgram; 3] = [
    CliProgram { id: PROGRAM_CLAUDE, label: "Claude Code", executables: &["claude.exe"] },
    CliProgram { id: PROGRAM_CODEX, label: "Codex", executables: &["codex.exe", "codex.cmd"] },
    CliProgram { id: PROGRAM_OPENCODE, label: "OpenCode", executables: &["opencode.exe", "opencode.cmd"] },
];

fn cmd_exe(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let root = env("SystemRoot").filter(|s| !s.is_empty()).unwrap_or_else(|| "C:\\Windows".to_string());
    PathBuf::from(root).join("System32").join("cmd.exe")
}

fn gentle_shell_cmd(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let local = env("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    Some(PathBuf::from(local).join("gentle-shell").join("bin").join("gentle-shell.cmd"))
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

/// The `PATH` entries that may be searched: absolute `X:\` or `X:/` directories only
/// (never the working directory, relative or UNC entries). Surrounding quotes are dropped.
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

fn is_cmd_script(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// A `.cmd` path goes through `cmd.exe /c`, where these characters change how the line is parsed.
fn cmd_safe_path(path: &Path) -> bool {
    !path.to_string_lossy().chars().any(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '\0'))
}

/// The first existing candidate in the first `PATH` directory that has one.
fn find_in_path(names: &[&str], env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    for dir in path_dirs(env) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() && (!is_cmd_script(&candidate) || cmd_safe_path(&candidate)) {
                return Some(candidate);
            }
        }
    }
    None
}

/// `target args...`: a `.cmd` shim runs through `cmd.exe /d /c`, anything else directly.
fn launch(target: PathBuf, args: Vec<OsString>, env: &dyn Fn(&str) -> Option<String>) -> Vec<OsString> {
    let mut argv: Vec<OsString> = if is_cmd_script(&target) {
        vec![cmd_exe(env).into(), "/d".into(), "/c".into(), target.into()]
    } else {
        vec![target.into()]
    };
    argv.extend(args);
    argv
}

/// The programs the host can start. `test-shell` exists only with the test flag set.
pub fn programs(env: &dyn Fn(&str) -> Option<String>) -> Vec<ProgramInfo> {
    let mut out = vec![ProgramInfo {
        id: PROGRAM_GENTLE_SHELL.into(),
        label: "Gentle Shell".into(),
        available: gentle_shell_cmd(env).map_or(false, |p| p.is_file()),
        can_resume: true,
    }];
    for cli in &CLI_PROGRAMS {
        out.push(ProgramInfo {
            id: cli.id.into(),
            label: cli.label.into(),
            available: find_in_path(cli.executables, env).is_some(),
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
    let known = id == PROGRAM_GENTLE_SHELL || id == super::console::PROGRAM_SHELL || CLI_PROGRAMS.iter().any(|c| c.id == id) || (id == PROGRAM_TEST_SHELL && test_shell_allowed(env));
    if !known {
        return Err(TermError::unknown_program());
    }
    let resume = resume.map(validate_resume_id).transpose()?;
    if resume.is_some() && (id == PROGRAM_TEST_SHELL || id == super::console::PROGRAM_SHELL) {
        return Err(TermError::resume_unsupported());
    }
    match id {
        super::console::PROGRAM_SHELL => {
            if !super::console::shell_exe(env).is_file() {
                return Err(TermError::program_missing());
            }
            Ok(ResolvedProgram { argv: super::console::shell_argv(env), linked_session_id: None })
        }
        PROGRAM_GENTLE_SHELL => {
            let script = gentle_shell_cmd(env).filter(|p| p.is_file()).ok_or_else(TermError::program_missing)?;
            // A new session gets a fresh id; resuming reuses the given one (Pi creates the
            // session when missing and continues it when it exists).
            let session = resume.map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let args = vec!["--".into(), "--session-id".into(), session.clone().into()];
            Ok(ResolvedProgram { argv: launch(script, args, env), linked_session_id: Some(session) })
        }
        PROGRAM_TEST_SHELL => Ok(ResolvedProgram {
            argv: vec![cmd_exe(env).into(), "/d".into(), "/q".into(), "/k".into()],
            linked_session_id: None,
        }),
        _ => {
            let cli = CLI_PROGRAMS.iter().find(|c| c.id == id).ok_or_else(TermError::unknown_program)?;
            let target = find_in_path(cli.executables, env).ok_or_else(TermError::program_missing)?;
            let args: Vec<OsString> = match (id, resume) {
                (_, None) => Vec::new(),
                (PROGRAM_CLAUDE, Some(r)) => vec!["--resume".into(), r.into()],
                (PROGRAM_CODEX, Some(r)) => vec!["resume".into(), r.into()],
                (_, Some(r)) => vec!["--session".into(), r.into()], // opencode
            };
            Ok(ResolvedProgram { argv: launch(target, args, env), linked_session_id: resume.map(str::to_string) })
        }
    }
}

/// Accepts only an absolute `X:\...` path to an existing directory on a local drive.
/// UNC, `\\?\` and `\\.\` device paths, drive-relative paths and files are rejected.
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

    fn no_env(_: &str) -> Option<String> {
        None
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
    fn remove_all_drops_every_occurrence() {
        assert_eq!(remove_all(b"\x1b[6nab\x1b[6n\x1b[6nc\x1b[6", b"\x1b[6n"), b"abc\x1b[6");
        assert_eq!(remove_all(b"", b"\x1b[6n"), b"");
        assert_eq!(remove_all(b"xyz", b""), b"xyz");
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
        assert_eq!(shell.argv, vec![OsString::from("C:\\Windows\\System32\\cmd.exe"), "/d".into(), "/q".into(), "/k".into()]);
        assert!(shell.linked_session_id.is_none());
        assert!(programs(&flag).iter().any(|p| p.id == PROGRAM_TEST_SHELL && p.available));
    }

    #[test]
    fn gentle_shell_resolves_to_its_script_with_a_fresh_session_id() {
        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        let bin = dir.join("gentle-shell").join("bin");
        let local = dir.to_string_lossy().to_string();
        let env = move |k: &str| match k {
            "LOCALAPPDATA" => Some(local.clone()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        };
        assert_eq!(resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap_err().code, "program_missing");
        assert!(!programs(&env)[0].available);

        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("gentle-shell.cmd"), "@echo off\r\n").unwrap();
        let a = resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap();
        let b = resolve_program(PROGRAM_GENTLE_SHELL, &env).unwrap();
        let id = a.linked_session_id.clone().unwrap();
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
        assert_ne!(a.linked_session_id, b.linked_session_id);
        assert_eq!(&a.argv[1..3], &[OsString::from("/d"), OsString::from("/c")]);
        assert_eq!(PathBuf::from(&a.argv[3]), bin.join("gentle-shell.cmd"));
        assert_eq!(&a.argv[4..], &[OsString::from("--"), "--session-id".into(), id.into()]);
        assert!(programs(&env)[0].available);
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ---- CLI programs (claude, codex, opencode) and "resume" -------------------------------

    /// A scratch PATH directory holding fake shims, and an env closure that only sees it.
    struct FakePath {
        dir: PathBuf,
    }

    impl FakePath {
        fn new(files: &[&str]) -> FakePath {
            let dir = std::env::temp_dir().join(format!("radar-term-path-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            for f in files {
                std::fs::write(dir.join(f), "@echo off\r\n").unwrap();
            }
            FakePath { dir }
        }
        fn env(&self) -> impl Fn(&str) -> Option<String> {
            let path = format!("\"{}\";relative\\bin;;C:\\definitely\\missing", self.dir.to_string_lossy());
            move |k: &str| match k {
                "PATH" => Some(path.clone()),
                "SystemRoot" => Some("C:\\Windows".to_string()),
                _ => None,
            }
        }
    }

    impl Drop for FakePath {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const RESUME_ID: &str = "0c9e8f3a-1b2d-4e5f-8a9b-123456789abc";

    fn cmd_prefix(script: &Path) -> Vec<OsString> {
        vec![OsString::from("C:\\Windows\\System32\\cmd.exe"), "/d".into(), "/c".into(), script.into()]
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
        assert_eq!(ids, ["gentle-shell", "claude", "codex", "opencode", "shell"]);
        assert_eq!(
            list.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
            ["Gentle Shell", "Claude Code", "Codex", "OpenCode", "Consola"]
        );
        // The console is Windows PowerShell, not something found on PATH.
        assert!(list.iter().filter(|p| p.id != "shell").all(|p| !p.available), "{list:?}");
        assert_eq!(resolve_program("claude", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("codex", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("opencode", &none.env()).unwrap_err().code, "program_missing");
        assert_eq!(resolve_program("claude", &no_env).unwrap_err().code, "program_missing", "no PATH at all");

        let all = FakePath::new(&["claude.exe", "codex.cmd", "opencode.cmd"]);
        let list = programs(&all.env());
        let state: Vec<(&str, bool, bool)> = list.iter().map(|p| (p.id.as_str(), p.available, p.can_resume)).collect();
        assert_eq!(
            state,
            [("gentle-shell", false, true), ("claude", true, true), ("codex", true, true), ("opencode", true, true), ("shell", true, false)]
        );

        // A name that is not the fixed executable name does not count.
        let wrong = FakePath::new(&["claude.cmd", "codex.ps1", "opencode.txt", "claude-code.exe"]);
        assert!(programs(&wrong.env()).iter().filter(|p| p.id != "shell").all(|p| !p.available));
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
    fn cli_argv_for_new_sessions_has_no_extra_arguments_and_no_linked_session() {
        let fake = FakePath::new(&["claude.exe", "codex.cmd", "opencode.cmd"]);
        let env = fake.env();
        let claude = resolve_program("claude", &env).unwrap();
        assert_eq!(claude.argv, vec![OsString::from(fake.dir.join("claude.exe"))], ".exe runs directly");
        assert!(claude.linked_session_id.is_none());
        let codex = resolve_program("codex", &env).unwrap();
        assert_eq!(codex.argv, cmd_prefix(&fake.dir.join("codex.cmd")), ".cmd runs through cmd.exe /d /c");
        assert!(codex.linked_session_id.is_none());
        let opencode = resolve_program("opencode", &env).unwrap();
        assert_eq!(opencode.argv, cmd_prefix(&fake.dir.join("opencode.cmd")));
        assert!(opencode.linked_session_id.is_none());
    }

    #[test]
    fn cli_argv_with_resume_uses_each_programs_own_flag_and_links_the_session() {
        let fake = FakePath::new(&["claude.exe", "codex.cmd", "opencode.cmd"]);
        let env = fake.env();
        let r = resolve_program_resume("claude", Some(RESUME_ID), &env).unwrap();
        assert_eq!(r.argv, vec![OsString::from(fake.dir.join("claude.exe")), "--resume".into(), RESUME_ID.into()]);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));

        let r = resolve_program_resume("codex", Some(RESUME_ID), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join("codex.cmd"));
        want.extend([OsString::from("resume"), RESUME_ID.into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));

        let r = resolve_program_resume("opencode", Some("ses_0123456789abcdef"), &env).unwrap();
        let mut want = cmd_prefix(&fake.dir.join("opencode.cmd"));
        want.extend([OsString::from("--session"), "ses_0123456789abcdef".into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some("ses_0123456789abcdef"));

        // `None` is exactly the plain resolver.
        assert_eq!(resolve_program_resume("codex", None, &env).unwrap(), resolve_program("codex", &env).unwrap());
    }

    #[test]
    fn gentle_shell_resume_reuses_the_session_id_flag_with_the_given_id() {
        let dir = std::env::temp_dir().join(format!("radar-term-prog-{}", uuid::Uuid::new_v4()));
        let bin = dir.join("gentle-shell").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("gentle-shell.cmd"), "@echo off\r\n").unwrap();
        let local = dir.to_string_lossy().to_string();
        let env = move |k: &str| match k {
            "LOCALAPPDATA" => Some(local.clone()),
            "SystemRoot" => Some("C:\\Windows".to_string()),
            _ => None,
        };
        let r = resolve_program_resume(PROGRAM_GENTLE_SHELL, Some(RESUME_ID), &env).unwrap();
        let mut want = cmd_prefix(&bin.join("gentle-shell.cmd"));
        want.extend([OsString::from("--"), "--session-id".into(), RESUME_ID.into()]);
        assert_eq!(r.argv, want);
        assert_eq!(r.linked_session_id.as_deref(), Some(RESUME_ID));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bad_resume_id_never_reaches_an_argv_for_any_program() {
        let fake = FakePath::new(&["claude.exe", "codex.cmd", "opencode.cmd"]);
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

    #[test]
    fn only_absolute_local_path_entries_are_searched() {
        let env = |k: &str| (k == "PATH").then(|| ".;bin;\"C:\\tools\";;  C:\\Users\\me\\bin  ;\\\\server\\share;D:rel;//x/y;C:\\tools".to_string());
        assert_eq!(path_dirs(&env), vec![PathBuf::from("C:\\tools"), PathBuf::from("C:\\Users\\me\\bin"), PathBuf::from("C:\\tools")]);
        assert!(path_dirs(&no_env).is_empty());
    }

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
