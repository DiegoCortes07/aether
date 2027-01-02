//! Private Linux PTY supervisor and `SO_PEERCRED`-authenticated `SOCK_SEQPACKET` input relay
//! for bounded remote provider login sessions.
//!
//! Security invariants:
//! - Control socket lives in private `/run/user/<uid>/` with mode `0600` and `SO_PEERCRED` UID check.
//! - Inbound user codes/URLs are held in volatile-zeroized buffers, never written to disk/logs,
//!   and echoed PTY bytes matching the submitted input are suppressed before logging.
//! - Outbound clickable sign-in URLs are validated against `aether_run::auth::valid_auth_url`
//!   before redaction; all logged output passes through `plain::plain` then `redact::redact`.

use aether_run::auth::{valid_auth_url, AuthPromptKind, AuthSessionState, MAX_AUTH_INPUT_BYTES};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            process::CommandExt,
        },
    },
    path::Path,
    process::{Child, Command},
    sync::atomic::{compiler_fence, Ordering},
    time::{Duration, Instant},
};

const MAX_AUTH_LOG_BYTES: u64 = 256 * 1024;
const BLOCK: usize = 8192;
const QUIET_MS: u64 = 400;
const ECHO_SUPPRESS_MS: u64 = 500;
const MAX_LINE_BUFFER: usize = 4096;
const INPUT_TAG: u8 = b'I';
const ACK_OK: u8 = b'K';
const ACK_ERR: u8 = b'E';
const ACK_BUSY: u8 = b'B';

/// Buffer whose backing bytes are volatile-zeroed on wipe/drop.
pub(super) struct ZeroBuf(Vec<u8>);

impl ZeroBuf {
    pub(super) fn from_vec(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        &self.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn wipe(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: `byte` is a valid mutable reference to initialized memory inside `self.0`.
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
        self.0.clear();
    }
}

impl Drop for ZeroBuf {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ParsedUpdate {
    pub state: AuthSessionState,
    pub url: Option<String>,
    pub user_code: Option<String>,
    pub prompt: Option<String>,
    pub prompt_kind: Option<AuthPromptKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionOutcome {
    Exited(Option<i32>),
    TimedOut,
}

fn check(rc: i32) -> io::Result<i32> {
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

fn progress(rc: isize) -> io::Result<Option<usize>> {
    match check(rc as i32) {
        Ok(n) => Ok(Some(n as usize)),
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
        Err(e) => Err(e),
    }
}

fn fd_read(fd: RawFd, buf: &mut [u8]) -> io::Result<Option<usize>> {
    progress(unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) })
}

fn fd_write(fd: RawFd, buf: &[u8]) -> io::Result<Option<usize>> {
    progress(unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) })
}

fn fd_send(fd: RawFd, buf: &[u8]) -> io::Result<bool> {
    Ok(progress(unsafe {
        libc::send(fd, buf.as_ptr().cast(), buf.len(), libc::MSG_NOSIGNAL)
    })?
    .is_some())
}

fn watch(fd: RawFd, events: i16) -> libc::pollfd {
    libc::pollfd { fd, events, revents: 0 }
}

fn hung(fd: &libc::pollfd) -> bool {
    fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

fn poll_fds(fds: &mut [libc::pollfd], timeout_ms: i32) -> io::Result<()> {
    match check(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout_ms) }) {
        Err(e) if e.kind() != io::ErrorKind::Interrupted => Err(e),
        _ => Ok(()),
    }
}

fn endpoint(path: &Path, bind: bool) -> io::Result<OwnedFd> {
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as _;
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (slot, byte) in addr.sun_path.iter_mut().zip(bytes) {
        *slot = *byte as _;
    }
    let flags = libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    unsafe {
        let socket = OwnedFd::from_raw_fd(check(libc::socket(libc::AF_UNIX, flags, 0))?);
        let addr_ptr = (&addr as *const libc::sockaddr_un).cast();
        let len = std::mem::size_of_val(&addr) as _;
        if bind {
            let dir = fs::symlink_metadata(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
            if !dir.is_dir() || dir.uid() != libc::geteuid() || dir.mode() & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            check(libc::bind(socket.as_raw_fd(), addr_ptr, len))?;
        } else {
            check(libc::connect(socket.as_raw_fd(), addr_ptr, len))?;
        }
        Ok(socket)
    }
}

fn authenticate(fd: RawFd) -> io::Result<()> {
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        check(libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        ))?;
        if cred.uid != libc::geteuid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

/// Send one single-line user input directly to the live auth PTY supervisor over its private
/// `SO_PEERCRED` socket. Zeroizes the staging buffer before returning.
pub(super) fn send_input(socket: &Path, input: &[u8]) -> Result<(), &'static str> {
    if input.len() > MAX_AUTH_INPUT_BYTES
        || input.iter().any(|b| matches!(b, 0 | b'\r' | b'\n'))
    {
        return Err("invalid_auth_input");
    }
    let fd = endpoint(socket, false).map_err(|e| match e.raw_os_error() {
        Some(libc::ENOENT | libc::ECONNREFUSED | libc::EAGAIN) => "auth_session_unavailable",
        _ => "auth_input_connect_failed",
    })?;
    authenticate(fd.as_raw_fd()).map_err(|_| "auth_peer_denied")?;

    let mut frame_bytes = Vec::with_capacity(1 + input.len());
    frame_bytes.push(INPUT_TAG);
    frame_bytes.extend_from_slice(input);
    let mut frame = ZeroBuf::from_vec(frame_bytes);

    let send_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if Instant::now() >= send_deadline {
            frame.wipe();
            return Err("auth_input_timeout");
        }
        match fd_send(fd.as_raw_fd(), frame.as_slice()) {
            Ok(true) => break,
            Ok(false) => {
                let _ = poll_fds(&mut [watch(fd.as_raw_fd(), libc::POLLOUT)], 50);
            }
            Err(_) => {
                frame.wipe();
                return Err("auth_input_send_failed");
            }
        }
    }
    frame.wipe();

    let ack_deadline = Instant::now() + Duration::from_secs(3);
    let mut ack = [0u8; 2];
    loop {
        if Instant::now() >= ack_deadline {
            return Err("auth_input_timeout");
        }
        match fd_read(fd.as_raw_fd(), &mut ack) {
            Ok(Some(0)) => return Err("auth_session_unavailable"),
            Ok(Some(1)) if ack[0] == ACK_OK => return Ok(()),
            Ok(Some(1)) if ack[0] == ACK_BUSY => return Err("auth_input_busy"),
            Ok(Some(_)) => return Err("auth_input_rejected"),
            Ok(None) => {
                let mut fds = [watch(fd.as_raw_fd(), libc::POLLIN)];
                let _ = poll_fds(&mut fds, 50);
                if fds[0].revents & libc::POLLIN == 0 && hung(&fds[0]) {
                    return Err("auth_session_unavailable");
                }
            }
            Err(_) => return Err("auth_input_failed"),
        }
    }
}

fn open_pty() -> io::Result<(OwnedFd, File)> {
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize {
        ws_row: 30,
        ws_col: 240,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        check(libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &size,
        ))?;
        let pair = (OwnedFd::from_raw_fd(master), File::from_raw_fd(slave));
        for fd in [master, slave] {
            check(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
        }
        check(libc::fcntl(master, libc::F_SETFL, libc::O_NONBLOCK))?;
        Ok(pair)
    }
}

fn spawn_in_pty(mut cmd: Command, slave: File) -> io::Result<Child> {
    cmd.stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    unsafe {
        cmd.pre_exec(|| {
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
            libc::umask(0o077);
            Ok(())
        });
    }
    cmd.spawn()
}

struct Bound<'a>(&'a Path);
impl Drop for Bound<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

struct EchoSuppressor {
    submitted: ZeroBuf,
    plain_submitted: ZeroBuf,
    until: Instant,
}

impl EchoSuppressor {
    fn new(submitted: &[u8]) -> Self {
        let lossy = String::from_utf8_lossy(submitted);
        let plain_bytes = crate::plain::plain(&lossy).into_bytes();
        Self {
            submitted: ZeroBuf::from_vec(submitted.to_vec()),
            plain_submitted: ZeroBuf::from_vec(plain_bytes),
            until: Instant::now() + Duration::from_millis(ECHO_SUPPRESS_MS),
        }
    }

    fn wipe(&mut self) {
        self.submitted.wipe();
        self.plain_submitted.wipe();
    }

    /// Raw chunk filter before buffering into `line_buf`.
    /// - Short inputs (`len < 4`, e.g. menu choices like `"1"`): never `strip_subslice` inside
    ///   arbitrary output so immediately following OAuth URLs cannot be corrupted; standalone
    ///   echoed lines are dropped in `filter_plain` after line reassembly.
    /// - Longer inputs (`len >= 4`): strip exact raw echoes immediately while leaving single-char
    ///   or ANSI-wrapped echoes intact for `plain::plain` + `filter_plain` to strip cleanly.
    fn filter_raw(&mut self, raw: &[u8], now: Instant) -> Vec<u8> {
        if self.submitted.is_empty() {
            return raw.to_vec();
        }
        let needle = self.submitted.as_slice();
        if needle.len() < 4 {
            if now >= self.until {
                self.wipe();
            }
            return raw.to_vec();
        }
        strip_subslice(raw, needle)
    }

    /// Post-`plain::plain` line filter invoked in `flush_line` before parsing and logging.
    fn filter_plain(&mut self, plain: &str, now: Instant) -> String {
        if self.plain_submitted.is_empty() {
            return plain.to_owned();
        }
        let needle = self.plain_submitted.as_slice();
        let active_window = now < self.until;
        if needle.len() < 4 {
            if !active_window {
                self.wipe();
                return plain.to_owned();
            }
            let trimmed_needle = trim_line_bytes(needle);
            if trimmed_needle.is_empty() {
                return plain.to_owned();
            }
            let mut kept = String::with_capacity(plain.len());
            for segment in plain.split_inclusive('\n') {
                if trim_line_bytes(segment.as_bytes()) == trimmed_needle {
                    continue;
                }
                kept.push_str(segment);
            }
            return kept;
        }

        // For `len >= 4`, strip exact occurrences of the submitted secret even after the short
        // echo window (catches slow char-by-char/ANSI-wrapped echoes and late error echoes).
        let stripped = match std::str::from_utf8(needle) {
            Ok(n) if !n.is_empty() => plain.replace(n, ""),
            _ => String::from_utf8_lossy(&strip_subslice(plain.as_bytes(), needle)).into_owned(),
        };
        if !active_window {
            return stripped;
        }
        // Within the 500ms echo window, also drop standalone lines that are partial echoes
        // (e.g. wrapped or truncated fragments of the submitted secret).
        let mut kept = String::with_capacity(stripped.len());
        for segment in stripped.split_inclusive('\n') {
            let trimmed = trim_line_bytes(segment.as_bytes());
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.len() >= 2 && contains_subslice(needle, trimmed) {
                continue;
            }
            kept.push_str(segment);
        }
        kept
    }
}

fn trim_line_bytes(bytes: &[u8]) -> &[u8] {
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t' | b'\r' | b'\n') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
        end -= 1;
    }
    &bytes[start..end]
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && needle.len() <= haystack.len()
        && haystack.windows(needle.len()).any(|w| w == needle)
}

fn strip_subslice(haystack: &[u8], needle: &[u8]) -> Vec<u8> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return haystack.to_vec();
    }
    let mut out = Vec::with_capacity(haystack.len());
    let mut i = 0;
    while i < haystack.len() {
        if i + needle.len() <= haystack.len() && &haystack[i..i + needle.len()] == needle {
            i += needle.len();
        } else {
            out.push(haystack[i]);
            i += 1;
        }
    }
    out
}

pub(super) struct Parser {
    profile: String,
    recent_lines: VecDeque<String>,
    state: AuthSessionState,
    url: Option<String>,
    user_code: Option<String>,
    prompt: Option<String>,
    prompt_kind: Option<AuthPromptKind>,
    pending_prompt: Option<(AuthPromptKind, String)>,
}

impl Parser {
    pub(super) fn new(profile: &str) -> Self {
        Self {
            profile: profile.to_owned(),
            recent_lines: VecDeque::with_capacity(8),
            state: AuthSessionState::Starting,
            url: None,
            user_code: None,
            prompt: None,
            prompt_kind: None,
            pending_prompt: None,
        }
    }

    pub(super) fn snapshot(&self) -> ParsedUpdate {
        ParsedUpdate {
            state: self.state,
            url: self.url.clone(),
            user_code: self.user_code.clone(),
            prompt: self.prompt.clone(),
            prompt_kind: self.prompt_kind,
        }
    }

    pub(super) fn notify_input_sent(&mut self) -> bool {
        let changed = self.state != AuthSessionState::Completing
            || self.prompt.is_some()
            || self.prompt_kind.is_some();
        self.state = AuthSessionState::Completing;
        self.prompt = None;
        self.prompt_kind = None;
        self.pending_prompt = None;
        changed
    }

    pub(super) fn feed_line(&mut self, plain_line: &str, flushed_partial: bool) -> bool {
        let line = plain_line.trim();
        if line.is_empty() {
            return false;
        }
        if self.recent_lines.len() >= 8 {
            self.recent_lines.pop_front();
        }
        self.recent_lines.push_back(line.to_owned());

        let mut changed = false;
        if let Some(found_url) = extract_url(&self.profile, line) {
            if self.url.as_deref() != Some(found_url.as_str()) {
                self.url = Some(found_url);
                changed = true;
            }
        }

        if let Some(code) = extract_user_code(line, &self.recent_lines) {
            if self.user_code.as_deref() != Some(code.as_str()) {
                self.user_code = Some(code);
                changed = true;
            }
        }

        if let Some(kind) = detect_prompt_kind(line) {
            let redacted_prompt = truncate_chars(&crate::redact::redact(line), 240);
            self.pending_prompt = Some((kind, redacted_prompt));
            if flushed_partial {
                changed |= self.promote_pending_prompt();
            }
        }

        if self.url.is_some()
            && self.user_code.is_some()
            && matches!(
                self.state,
                AuthSessionState::Starting | AuthSessionState::Completing
            )
            && self.pending_prompt.is_none()
        {
            self.state = AuthSessionState::AwaitingBrowser;
            changed = true;
        }

        changed
    }

    pub(super) fn on_quiet(&mut self) -> bool {
        if self.promote_pending_prompt() {
            return true;
        }
        if self.state == AuthSessionState::Starting && self.url.is_some() {
            self.state = AuthSessionState::AwaitingBrowser;
            return true;
        }
        false
    }

    fn promote_pending_prompt(&mut self) -> bool {
        let Some((kind, text)) = self.pending_prompt.take() else {
            return false;
        };
        let changed = self.state != AuthSessionState::AwaitingCode
            || self.prompt_kind != Some(kind)
            || self.prompt.as_deref() != Some(text.as_str());
        self.state = AuthSessionState::AwaitingCode;
        self.prompt_kind = Some(kind);
        self.prompt = Some(text);
        changed
    }
}

pub(super) fn extract_url(profile: &str, line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(idx) = rest.find("https://") {
        let tail = &rest[idx..];
        let end = tail
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')' | ']' | '}')
            })
            .unwrap_or(tail.len());
        let candidate = tail[..end].trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'));
        let lower = candidate.to_ascii_lowercase();
        let has_secret_param = ["access_token=", "refresh_token=", "client_secret=", "id_token="]
            .iter()
            .any(|p| lower.contains(p));
        if !has_secret_param && valid_auth_url(profile, candidate) {
            return Some(candidate.to_owned());
        }
        rest = &tail["https://".len()..];
    }
    None
}

pub(super) fn extract_user_code(line: &str, recent: &VecDeque<String>) -> Option<String> {
    const CUES: &[&str] = &[
        "code",
        "enter",
        "código",
        "codigo",
        "one-time",
        "device",
        "verification",
        "verify",
    ];
    let has_cue = recent
        .iter()
        .rev()
        .take(3)
        .any(|l| {
            let low = l.to_ascii_lowercase();
            CUES.iter().any(|c| low.contains(c))
        });
    if !has_cue {
        return None;
    }
    const STOPWORDS: &[&str] = &[
        "ONE-TIME", "SIGN-IN", "READ-ONLY", "NON-ZERO", "USER-CODE", "AUTH-CODE", "OPEN-AUTH",
        "HTTP-POST", "AUTO-SAVE",
    ];
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        // Skip URLs completely so URL query values never match as device codes.
        if bytes[i..].starts_with(b"https://") || bytes[i..].starts_with(b"http://") {
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        if bytes[i].is_ascii_uppercase() || bytes[i].is_ascii_digit() {
            let start = i;
            while i < len
                && (bytes[i].is_ascii_uppercase()
                    || bytes[i].is_ascii_digit()
                    || bytes[i] == b'-')
            {
                i += 1;
            }
            let left_ok = start == 0
                || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'-');
            let right_ok =
                i == len || !(bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-');
            if left_ok && right_ok {
                let candidate = &line[start..i];
                if let Some((left, right)) = candidate.split_once('-') {
                    if !right.contains('-')
                        && (4..=5).contains(&left.len())
                        && (4..=5).contains(&right.len())
                        && !STOPWORDS.contains(&candidate)
                    {
                        return Some(candidate.to_owned());
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

pub(super) fn detect_prompt_kind(line: &str) -> Option<AuthPromptKind> {
    let lower = line.to_ascii_lowercase();
    const CALLBACK_CUES: &[&str] = &[
        "callback url",
        "redirect url",
        "redirect uri",
        "paste the url",
        "paste the redirect",
        "paste the callback",
        "enter the url",
        "enter callback",
        "paste callback",
    ];
    if CALLBACK_CUES.iter().any(|c| lower.contains(c)) {
        return Some(AuthPromptKind::CallbackUrl);
    }

    const CODE_CUES: &[&str] = &[
        "paste code",
        "paste the code",
        "enter code",
        "enter the code",
        "authorization code",
        "authentication code",
        "verification code",
        "auth code",
        "paste authentication",
        "paste authorization",
        "enter api key",
        "paste your",
        "code here",
        "enter verification",
        "paste it here",
        "paste the token",
        "enter your code",
    ];
    // Avoid triggering on device-code instruction lines like "Enter this one-time code on the page".
    let is_device_instruction =
        lower.contains("one-time") || lower.contains("in your browser") || lower.contains("on the page");
    if !is_device_instruction && CODE_CUES.iter().any(|c| lower.contains(c)) {
        return Some(AuthPromptKind::Code);
    }

    const CHOICE_CUES: &[&str] = &[
        "select ",
        "choose ",
        "which provider",
        "pick a",
        "use arrow keys",
        "select provider",
        "select login",
        "select auth",
        "select method",
    ];
    if CHOICE_CUES.iter().any(|c| lower.contains(c)) {
        return Some(AuthPromptKind::Choice);
    }

    const ENTER_CUES: &[&str] = &[
        "press enter",
        "hit enter",
        "press return",
        "press any key",
    ];
    if ENTER_CUES.iter().any(|c| lower.contains(c)) {
        return Some(AuthPromptKind::Enter);
    }

    None
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

struct PendingPeer {
    fd: OwnedFd,
    accepted_at: Instant,
}

/// Runs `command` under a private PTY, relaying single-line inputs from `socket` (authenticated
/// with `SO_PEERCRED`), writing sanitized & redacted output to `log_path`, and invoking
/// `on_update` whenever parsed session state/URL/code/prompt changes.
pub(super) fn run(
    command: Command,
    socket: &Path,
    log_path: &Path,
    profile: &str,
    ttl: Duration,
    mut on_update: impl FnMut(&ParsedUpdate),
) -> Result<SessionOutcome, String> {
    let listener = endpoint(socket, true).map_err(|_| "auth_socket_bind_failed")?;
    let _bound = Bound(socket);
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))
        .map_err(|_| "auth_socket_permissions")?;
    check(unsafe { libc::listen(listener.as_raw_fd(), 4) })
        .map_err(|_| "auth_socket_listen_failed")?;

    let mut log_file = open_log_append(log_path)?;
    let mut log_bytes = log_file.metadata().map(|m| m.len()).unwrap_or(0);

    let (master, slave) = open_pty().map_err(|_| "auth_pty_open_failed")?;
    let mut child = spawn_in_pty(command, slave).map_err(|_| "auth_pty_spawn_failed")?;
    let child_pgid = child.id() as libc::pid_t;

    let deadline = Instant::now() + ttl;
    let mut parser = Parser::new(profile);
    let mut suppressor: Option<EchoSuppressor> = None;
    let mut pending_write = ZeroBuf::from_vec(Vec::new());
    let mut write_offset: usize = 0;
    let mut peer: Option<PendingPeer> = None;
    let mut line_buf: Vec<u8> = Vec::new();
    let mut last_output = Instant::now();
    let mut quiet_fired = false;
    let mut eof = false;
    let mut ended_at: Option<Instant> = None;

    loop {
        let now = Instant::now();
        if now >= deadline {
            kill_group(&mut child, child_pgid);
            pending_write.wipe();
            if let Some(mut s) = suppressor.take() {
                s.wipe();
            }
            wipe_bytes(&mut line_buf);
            return Ok(SessionOutcome::TimedOut);
        }

        let has_pending_write = write_offset < pending_write.as_slice().len();
        let mut pty_fd = watch(
            if eof && !has_pending_write {
                -1
            } else {
                master.as_raw_fd()
            },
            0,
        );
        if !eof {
            pty_fd.events |= libc::POLLIN;
        }
        if has_pending_write {
            pty_fd.events |= libc::POLLOUT;
        }
        let mut peer_fd = watch(
            peer.as_ref().map_or(-1, |p| p.fd.as_raw_fd()),
            if peer.is_some() { libc::POLLIN } else { 0 },
        );
        let listener_fd = watch(
            if peer.is_none() {
                listener.as_raw_fd()
            } else {
                -1
            },
            if peer.is_none() { libc::POLLIN } else { 0 },
        );

        let mut fds = [pty_fd, peer_fd, listener_fd];
        poll_fds(&mut fds, 50).map_err(|_| "auth_pty_poll_failed")?;
        pty_fd = fds[0];
        peer_fd = fds[1];

        // Accept one control peer at a time.
        if peer.is_none() && fds[2].revents & libc::POLLIN != 0 {
            let flags = libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
            if let Ok(raw_fd) = check(unsafe {
                libc::accept4(listener.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), flags)
            }) {
                let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
                if authenticate(fd.as_raw_fd()).is_ok() {
                    peer = Some(PendingPeer {
                        fd,
                        accepted_at: Instant::now(),
                    });
                }
            }
        }

        // Read single-line input frame from authenticated peer.
        if let Some(current_peer) = peer.as_ref() {
            if (peer_fd.revents & libc::POLLIN == 0 && hung(&peer_fd))
                || current_peer.accepted_at.elapsed() > Duration::from_secs(2)
            {
                peer = None;
            } else if peer_fd.revents & libc::POLLIN != 0 {
                let mut pkt = ZeroBuf::from_vec(vec![0u8; 1 + MAX_AUTH_INPUT_BYTES + 1]);
                let read_res = unsafe {
                    progress(libc::read(
                        current_peer.fd.as_raw_fd(),
                        pkt.0.as_mut_ptr().cast(),
                        pkt.0.len(),
                    ))
                };
                match read_res {
                    Ok(Some(0)) => {
                        pkt.wipe();
                        peer = None;
                    }
                    Ok(Some(n)) if n >= 1 && n <= 1 + MAX_AUTH_INPUT_BYTES && pkt.0[0] == INPUT_TAG => {
                        let payload = &pkt.0[1..n];
                        let valid = !payload.iter().any(|b| matches!(b, 0 | b'\r' | b'\n'));
                        if !valid {
                            let _ = fd_send(current_peer.fd.as_raw_fd(), &[ACK_ERR]);
                        } else if write_offset < pending_write.as_slice().len() {
                            let _ = fd_send(current_peer.fd.as_raw_fd(), &[ACK_BUSY]);
                        } else {
                            let mut to_send = Vec::with_capacity(payload.len() + 1);
                            to_send.extend_from_slice(payload);
                            to_send.push(b'\r');
                            if !payload.is_empty() {
                                suppressor = Some(EchoSuppressor::new(payload));
                            }
                            pending_write = ZeroBuf::from_vec(to_send);
                            write_offset = 0;
                            let _ = fd_send(current_peer.fd.as_raw_fd(), &[ACK_OK]);
                            if parser.notify_input_sent() {
                                on_update(&parser.snapshot());
                            }
                        }
                        pkt.wipe();
                        peer = None;
                    }
                    Ok(Some(_)) | Err(_) => {
                        let _ = fd_send(current_peer.fd.as_raw_fd(), &[ACK_ERR]);
                        pkt.wipe();
                        peer = None;
                    }
                    Ok(None) => {
                        pkt.wipe();
                    }
                }
            }
        }

        // Write pending user input directly to PTY master and wipe once sent.
        if write_offset < pending_write.as_slice().len() {
            let remaining = &pending_write.as_slice()[write_offset..];
            match fd_write(master.as_raw_fd(), remaining) {
                Ok(Some(n)) => {
                    write_offset += n;
                    if write_offset >= pending_write.as_slice().len() {
                        pending_write.wipe();
                        write_offset = 0;
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    pending_write.wipe();
                    write_offset = 0;
                }
            }
        }

        // Drain PTY output.
        if !eof && pty_fd.revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            let mut buf = [0u8; BLOCK];
            match fd_read(master.as_raw_fd(), &mut buf) {
                Ok(Some(0)) => eof = true,
                Err(e) if e.raw_os_error() == Some(libc::EIO) => eof = true,
                Err(_) => {
                    kill_group(&mut child, child_pgid);
                    return Err("auth_pty_read_failed".into());
                }
                Ok(None) => {}
                Ok(Some(n)) => {
                    let filtered = match &mut suppressor {
                        Some(sup) => sup.filter_raw(&buf[..n], Instant::now()),
                        None => buf[..n].to_vec(),
                    };
                    if !filtered.is_empty() {
                        last_output = Instant::now();
                        quiet_fired = false;
                        line_buf.extend_from_slice(&filtered);
                        while let Some(pos) = line_buf.iter().position(|b| *b == b'\n') {
                            let line: Vec<u8> = line_buf.drain(..=pos).collect();
                            flush_line(
                                &line,
                                false,
                                &mut suppressor,
                                &mut parser,
                                &mut log_file,
                                &mut log_bytes,
                                &mut on_update,
                            );
                        }
                        if line_buf.len() >= MAX_LINE_BUFFER {
                            let chunk = std::mem::take(&mut line_buf);
                            flush_line(
                                &chunk,
                                false,
                                &mut suppressor,
                                &mut parser,
                                &mut log_file,
                                &mut log_bytes,
                                &mut on_update,
                            );
                        }
                    }
                }
            }
        }

        // Quiet window: flush partial prompt line (without trailing '\n') and promote awaiting state.
        if !quiet_fired && last_output.elapsed() >= Duration::from_millis(QUIET_MS) {
            quiet_fired = true;
            if !line_buf.is_empty() {
                let partial = std::mem::take(&mut line_buf);
                flush_line(
                    &partial,
                    true,
                    &mut suppressor,
                    &mut parser,
                    &mut log_file,
                    &mut log_bytes,
                    &mut on_update,
                );
            }
            if parser.on_quiet() {
                on_update(&parser.snapshot());
            }
        }

        // Check child exit.
        if let Some(status) = child.try_wait().map_err(|_| "auth_pty_wait_failed")? {
            let elapsed = ended_at.get_or_insert_with(Instant::now).elapsed();
            if eof || elapsed >= Duration::from_millis(500) {
                if !line_buf.is_empty() {
                    let tail = std::mem::take(&mut line_buf);
                    flush_line(
                        &tail,
                        false,
                        &mut suppressor,
                        &mut parser,
                        &mut log_file,
                        &mut log_bytes,
                        &mut on_update,
                    );
                }
                pending_write.wipe();
                if let Some(mut s) = suppressor.take() {
                    s.wipe();
                }
                return Ok(SessionOutcome::Exited(status.code()));
            }
        }
    }
}

fn wipe_bytes(buf: &mut Vec<u8>) {
    for byte in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
    buf.clear();
}

fn flush_line(
    raw_line: &[u8],
    flushed_partial: bool,
    suppressor: &mut Option<EchoSuppressor>,
    parser: &mut Parser,
    log_file: &mut File,
    log_bytes: &mut u64,
    on_update: &mut dyn FnMut(&ParsedUpdate),
) {
    if raw_line.is_empty() {
        return;
    }
    let lossy = String::from_utf8_lossy(raw_line);
    let plain = crate::plain::plain(&lossy);
    let cleaned = match suppressor.as_mut() {
        Some(sup) => sup.filter_plain(&plain, Instant::now()),
        None => plain,
    };
    if cleaned.trim().is_empty() {
        return;
    }
    for subline in cleaned.split('\n') {
        if parser.feed_line(subline, flushed_partial) {
            on_update(&parser.snapshot());
        }
    }
    let mut redacted = crate::redact::redact(&cleaned);
    if !redacted.is_empty() {
        if !redacted.ends_with('\n') {
            redacted.push('\n');
        }
        let room = MAX_AUTH_LOG_BYTES.saturating_sub(*log_bytes) as usize;
        if room > 0 {
            let mut take = redacted.len().min(room);
            while take > 0 && !redacted.is_char_boundary(take) {
                take -= 1;
            }
            if take > 0 && log_file.write_all(&redacted.as_bytes()[..take]).is_ok() {
                let _ = log_file.flush();
                *log_bytes = log_bytes.saturating_add(take as u64);
            }
        }
    }
}

fn open_log_append(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| "auth_log_unavailable")?;
    let meta = file.metadata().map_err(|_| "auth_log_unavailable")?;
    if !crate::private_state::private_regular(&meta) {
        return Err("auth_log_unsafe".into());
    }
    Ok(file)
}

fn kill_group(child: &mut Child, pgid: libc::pid_t) {
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
