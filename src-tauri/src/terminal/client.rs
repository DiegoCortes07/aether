//! Radar's side of the terminal host: connects (or starts the host) lazily, correlates
//! replies by `rid`, and forwards host events to a sink.
//! Dropping or closing the client only disconnects: sessions and the host keep running.

use super::base64;
use super::sys::retry_while_text_busy;
use super::protocol::{self, ExpectedOwner, HostInfo, ProgramInfo, SessionInfo, TermError, PROTOCOL_VERSION};
use aether_run::agent::LaunchMode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

mod views;
use views::Views;

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
pub const SPAWN_TIMEOUT: Duration = Duration::from_secs(15);
/// How long to keep trying to reach a host (starting one if needed) before giving up.
const CONNECT_DEADLINE: Duration = Duration::from_secs(10);
/// A started host that has not written `host.json` by then is started again.
const RELAUNCH_AFTER: Duration = Duration::from_secs(3);
/// Host frames can exceed the 1 MiB request limit: a full snapshot is ~1.4 MiB of base64.
const MAX_HOST_FRAME: usize = 4 * protocol::MAX_FRAME;
/// How the name of every host copy starts (`host_copy_name`).
const HOST_COPY: &str = "agent-radar-host-";

/// Where the host executable comes from and where its state lives.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// An executable that understands `--terminal-host` (normally Radar itself).
    pub exe: PathBuf,
    pub base_dir: PathBuf,
    /// Extra environment for a host this client starts (tests set the idle timeout here).
    pub host_env: Vec<(String, String)>,
}

impl ClientConfig {
    /// The Radar executable that the user started and the default (or `AGENT_RADAR_TERMINAL_DIR`) directory.
    pub fn for_app() -> Self {
        ClientConfig {
            exe: crate::platform_paths::app_exe().unwrap_or_default(),
            base_dir: super::base_dir(),
            host_env: Vec::new(),
        }
    }
}

/// Something the host reported without being asked.
#[derive(Debug, Clone, PartialEq)]
pub enum TermEvent {
    /// Terminal bytes (base64). `snapshot` is the full scrollback sent on attach: the
    /// view should reset before writing it.
    Output { id: String, data: String, snapshot: bool },
    Exit { id: String, code: Option<i64> },
    /// The session list changed (spawn, exit, forget, or a reconnect).
    List(Vec<SessionInfo>),
}

impl TermEvent {
    /// Event name: `term-output`, `term-exit` or `term-list`.
    pub fn name(&self) -> &'static str {
        match self {
            TermEvent::Output { .. } => "term-output",
            TermEvent::Exit { .. } => "term-exit",
            TermEvent::List(_) => "term-list",
        }
    }
    pub fn payload(&self) -> Value {
        match self {
            TermEvent::Output { id, data, snapshot } => json!({ "id": id, "data": data, "snapshot": snapshot }),
            TermEvent::Exit { id, code } => json!({ "id": id, "code": code }),
            TermEvent::List(sessions) => json!(sessions),
        }
    }
}

pub type EventSink = Arc<dyn Fn(TermEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spawned {
    pub id: String,
    pub linked_session_id: Option<String>,
}

type Pending = Mutex<HashMap<u64, Sender<Result<Value, TermError>>>>;

struct Conn {
    writer: Mutex<TcpStream>,
    pending: Pending,
    next_rid: AtomicU64,
    dead: AtomicBool,
    host_pid: u32,
    /// Where the host listens: its listener lives as long as its process, so a refused connect means it exited.
    port: u16,
    /// The host's `HOST_BUILD_ID` from `hello`; `None` for a host built before it reported one.
    build: Option<String>,
    /// Optional launch capabilities from `hello` (`protocol::HOST_FEATURES`); `None` for hosts built before they
    /// advertised any. The build id alone is not a capability list.
    features: Option<Vec<String>>,
    /// The host's protocol: `PROTOCOL_VERSION`, or an older one this client still understands (`protocol::older_host`).
    version: u32,
}

enum CallError {
    /// The request never left: safe to retry on a new connection.
    NotSent,
    Failed(TermError),
}

impl Conn {
    fn call(&self, op: &str, mut fields: Value, timeout: Duration) -> Result<Value, CallError> {
        if self.dead.load(Ordering::SeqCst) {
            return Err(CallError::NotSent);
        }
        let rid = self.next_rid.fetch_add(1, Ordering::SeqCst);
        fields["rid"] = json!(rid);
        fields["op"] = json!(op);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(rid, tx);
        let mut line = fields.to_string().into_bytes();
        line.push(b'\n');
        let sent = self.writer.lock().unwrap().write_all(&line);
        if sent.is_err() {
            self.pending.lock().unwrap().remove(&rid);
            self.mark_dead();
            return Err(CallError::NotSent);
        }
        match rx.recv_timeout(timeout) {
            Ok(reply) => reply.map_err(CallError::Failed),
            Err(RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&rid);
                Err(CallError::Failed(TermError::timeout()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(CallError::Failed(TermError::disconnected())),
        }
    }

    fn mark_dead(&self) {
        self.dead.store(true, Ordering::SeqCst);
        let _ = self.writer.lock().unwrap().shutdown(Shutdown::Both);
        self.pending.lock().unwrap().clear(); // waiting callers see `disconnected`
    }
}

struct Inner {
    cfg: ClientConfig,
    sink: EventSink,
    conn: Mutex<Option<Arc<Conn>>>,
    connecting: Mutex<()>,
    /// Sessions this client is attached to, re-attached after a reconnect.
    attached: Mutex<HashSet<String>>,
    closed: AtomicBool,
    existing_only: bool,
}

/// Connects to the terminal host on first use. Cheap to create; never kills sessions.
///
/// Terminals run in the shared host and cloud views in hosts of their own (`views`). Callers see one list, and a request
/// about a terminal goes to the host that runs it.
pub struct TerminalClient {
    inner: Arc<Inner>,
    views: Views,
}

impl TerminalClient {
    pub fn new(cfg: ClientConfig, sink: EventSink) -> Self {
        Self::configured(cfg, sink, false)
    }

    /// A view of an existing host must never start a replacement host.
    pub fn existing(cfg: ClientConfig, sink: EventSink) -> Self {
        Self::configured(cfg, sink, true)
    }

    fn configured(cfg: ClientConfig, sink: EventSink, existing_only: bool) -> Self {
        let views = Views::new(cfg.clone(), sink.clone(), existing_only);
        TerminalClient { inner: Inner::new(cfg, sink, existing_only), views }
    }

    /// Whether any terminal host is up. Never starts one.
    pub fn running(&self) -> bool {
        self.shared_running() || self.views.running()
    }

    fn shared_running(&self) -> bool {
        self.host_pid().is_some()
            || protocol::read_host_info(&super::host_file(&self.inner.cfg.base_dir)).is_some_and(|info| probe_host(&info))
    }

    fn shared_list(&self) -> Result<Vec<SessionInfo>, TermError> {
        let sessions: Vec<SessionInfo> = parse(self.inner.request("list", json!({}), REQUEST_TIMEOUT)?)?;
        self.views.remember(&sessions, None);
        Ok(sessions)
    }

    /// The host that runs terminal `id`: the shared one unless a view host lists it.
    fn host_of(&self, id: &str) -> Result<Arc<Inner>, TermError> {
        let silent = match self.views.home(id) {
            Ok(home) => return Ok(home.unwrap_or_else(|| self.inner.clone())),
            Err(err) => err,
        };
        // A view host that does not answer may run it, unless the shared one says that it does.
        let shared = self.shared_running() && self.shared_list()?.iter().any(|s| s.id == id);
        if shared { Ok(self.inner.clone()) } else { Err(silent) }
    }

    pub fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        parse(self.inner.request("programs", json!({}), REQUEST_TIMEOUT)?)
    }

    /// Every terminal: the shared host's, then the cloud views. Views alone never start a shared host.
    pub fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        let views = match self.views.list() {
            Some(views) if !self.shared_running() => return Ok(views),
            views => views.unwrap_or_default(),
        };
        let mut sessions = self.shared_list()?;
        sessions.extend(views);
        Ok(sessions)
    }

    /// Terminal `id` as its own host reports it now: another host that is slow or gone has no say in it.
    pub fn session(&self, id: &str) -> Result<SessionInfo, TermError> {
        let sessions: Vec<SessionInfo> = parse(self.host_of(id)?.request("list", json!({}), REQUEST_TIMEOUT)?)?;
        sessions.into_iter().find(|s| s.id == id).ok_or_else(TermError::not_found)
    }

    pub fn spawn(&self, program: &str, cwd: &str, title: Option<&str>, cols: u16, rows: u16) -> Result<Spawned, TermError> {
        self.spawn_resume(program, cwd, title, None, cols, rows)
    }

    /// Like `spawn`, continuing the session `resume` (validated by the host; unsupported programs are refused).
    pub fn spawn_resume(&self, program: &str, cwd: &str, title: Option<&str>, resume: Option<&str>, cols: u16, rows: u16) -> Result<Spawned, TermError> {
        let mut fields = json!({ "program": program, "cwd": cwd, "title": title, "cols": cols, "rows": rows });
        if let Some(resume) = resume {
            fields["resume"] = json!(resume);
        }
        if program == protocol::PROGRAM_OPENCODE {
            return parse(self.inner.request_feature_launch("spawn", fields, protocol::HOST_FEATURE_OPENCODE)?);
        }
        if program == protocol::PROGRAM_CLOUD {
            return self.spawn_view(cwd, resume.ok_or_else(TermError::bad_resume)?, fields);
        }
        self.inner.leave_older_host()?;
        parse(self.inner.request("spawn", fields, SPAWN_TIMEOUT)?)
    }

    /// Opens the cloud view of `run` in the view host of this executable, whatever the shared host is and runs. A run
    /// has one view: a live one is reused wherever it is, also in a host left by another build.
    fn spawn_view(&self, cwd: &str, run: &str, fields: Value) -> Result<Spawned, TermError> {
        let (link, folder) = (format!("cloud-{run}"), crate::assistant::norm_workspace(cwd));
        // A shared host that does not answer has nothing to reuse, and is no reason to refuse the view.
        let mut open = self.views.list().unwrap_or_default();
        if self.shared_running() {
            open.extend(self.shared_list().unwrap_or_default());
        }
        let view = open.into_iter().find(|s| {
            s.alive && s.program == protocol::PROGRAM_CLOUD && s.linked_session_id.as_ref() == Some(&link)
                && crate::assistant::norm_workspace(&s.cwd) == folder
        });
        match view {
            Some(view) => Ok(Spawned { id: view.id, linked_session_id: view.linked_session_id }),
            None => self.views.spawn(fields),
        }
    }

    /// Read-only preflight check before creating a worktree or asking for launch confirmation: detects incompatible hosts
    /// with live terminals without asking them to shut down. It also reports which optional parts of the launch a busy
    /// host of another build will leave out (`launch_compatibility`).
    /// Never starts a new host, never asks the running host to shut down, and never leaks a background connection/thread.
    pub fn preflight_launch(&self, program: &str, options: &protocol::LaunchOptions) -> Result<(), TermError> {
        self.launch_compatibility(program, options).blocker.map_or(Ok(()), Err)
    }

    /// What this client will adapt if the launch happens now on a busy host of another build, without changing anything.
    /// Empty when the launch needs no adaptation or the host will be replaced or started.
    pub fn launch_adaptations(&self, program: &str, options: &protocol::LaunchOptions) -> Vec<protocol::LaunchAdaptation> {
        self.launch_compatibility(program, options).adaptations
    }

    /// Single read-only compatibility check shared by preflight and the launch notes: the same feature decisions drive
    /// `spawn_launch`, so an incompatibility is reported before the model selector and never only after a worktree exists.
    pub fn launch_compatibility(&self, program: &str, options: &protocol::LaunchOptions) -> protocol::LaunchCompatibility {
        if let Some(conn) = self.inner.live_conn() {
            let caps = Capabilities::from_conn(&conn);
            return compatibility_for_host(program, options, caps.version, caps.build, caps.features, || live_terminals(&conn));
        }
        // No cached client connection: run a short-lived synchronous probe and close the TCP stream immediately
        // (no background `read_loop` thread, no `Host.clients` slot leak, and no `shutdown` RPC).
        let Some(info) = protocol::read_host_info(&super::host_file(&self.inner.cfg.base_dir)) else { return protocol::LaunchCompatibility::default() };
        let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
        let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else { return protocol::LaunchCompatibility::default() };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let Ok(mut writer) = stream.try_clone() else { return protocol::LaunchCompatibility::default() };
        let Ok(read_stream) = stream.try_clone() else { return protocol::LaunchCompatibility::default() };
        let mut reader = BufReader::new(read_stream);
        let mut hello = json!({ "rid": 0, "op": "hello", "token": info.token }).to_string().into_bytes();
        hello.push(b'\n');
        let mut result = protocol::LaunchCompatibility::default();
        if writer.write_all(&hello).is_ok() {
            if let Ok(Some(frame)) = protocol::read_frame(&mut reader, MAX_HOST_FRAME) {
                if let Ok(reply) = serde_json::from_slice::<Value>(&frame) {
                    if reply.get("ok") == Some(&Value::Bool(true)) {
                        let remote_version = reply["result"]["version"].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(info.version);
                        let build = reply["result"]["build"].as_str().map(str::to_owned);
                        let features = features_from(&reply["result"]);
                        result = compatibility_for_host(program, options, remote_version, build, features, || count_active_terminals(&mut writer, &mut reader));
                    }
                }
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        result
    }

    /// Like `spawn_resume`, with the model, effort and profile in `options`. Gentle Shell choices require an authenticated,
    /// versioned v2 host with a nonempty build identity, and are sent on that same connection. A host of another build
    /// that advertises the needed features is used too; an older busy host gets the launch adapted instead of refused.
    pub fn spawn_launch(&self, program: &str, cwd: &str, title: Option<&str>, resume: Option<&str>, options: &protocol::LaunchOptions, cols: u16, rows: u16) -> Result<Spawned, TermError> {
        if let Some(mode) = options.mode {
            mode.validate(program).map_err(|_| TermError::launch_unsupported())?;
        }
        // The assistant's resume adapter comes through here even with no options.
        // Only Compute uses spawn_resume directly with the internal cloud program.
        if program == protocol::PROGRAM_CLOUD {
            return Err(TermError::launch_unsupported());
        }
        if options.is_empty() && !options.shared_cargo_target {
            return self.spawn_resume(program, cwd, title, resume, cols, rows);
        }
        if program == protocol::PROGRAM_OPENCODE {
            let fields = launch_fields(program, cwd, title, resume, options, cols, rows);
            return parse(self.inner.request_feature_launch("spawn_launch", fields, protocol::HOST_FEATURE_OPENCODE).map_err(outdated_host)?);
        }
        if program == protocol::PROGRAM_GENTLE_SHELL {
            // A tagged v2 host knows the Gentle Shell handoff. Other fields (permissions, shared Cargo) need a host
            // that advertises them; a shared-Cargo refusal is retried by with_shared_cargo.
            let fields = launch_fields(program, cwd, title, resume, options, cols, rows);
            let compatible = |caps: &Capabilities| caps.version == PROTOCOL_VERSION
                && (caps.same_build()
                    || ((options.model.is_none() && options.effort.is_none() && options.profile.is_none())
                        || caps.supports(protocol::HOST_FEATURE_GENTLE_CHOICES))
                        && (!options.shared_cargo_target || caps.supports(protocol::HOST_FEATURE_SHARED_CARGO))
                        && (options.permissions.is_none() || caps.supports(protocol::HOST_FEATURE_PERMISSIONS)));
            let mut conn = self.inner.connection()?;
            if !compatible(&Capabilities::from_conn(&conn)) {
                if conn.version == PROTOCOL_VERSION && live_terminals(&conn) != Some(0) {
                    return Err(TermError::host_stale());
                }
                conn = self.inner.ensure_launch_host(|caps| compatible(caps))?;
                if !compatible(&Capabilities::from_conn(&conn)) { return Err(TermError::host_stale()); }
            }
            // Never let request() reconnect and deliver the launch to an unchecked host.
            return match conn.call("spawn_launch", fields, SPAWN_TIMEOUT) {
                Ok(value) => parse(value),
                Err(CallError::Failed(err)) => Err(outdated_host(err)),
                Err(CallError::NotSent) => Err(TermError::disconnected()),
            };
        }
        // Programs that take model and effort on their command line work on any v2 host. A host of another build that
        // advertises a feature applies it; a busy host that does not is kept and the launch is sent without the
        // degradable parts (never dropping model, effort or profile). An unsupported permission mode cannot be degraded
        // and keeps the old refusal; an unsupported shared Cargo target returns host_stale so with_shared_cargo retries.
        for _ in 0..2 {
            let conn = self.inner.ensure_launch_host(|caps| {
                hard_launch_blocker(program, options, caps).is_none()
                    && (!options.shared_cargo_target || caps.supports(protocol::HOST_FEATURE_SHARED_CARGO))
            })?;
            let caps = Capabilities::from_conn(&conn);
            if let Some(err) = hard_launch_blocker(program, options, &caps) { return Err(err); }
            let mut effective = options.clone();
            if effective.mission_web.is_some() && !caps.supports(protocol::HOST_FEATURE_MISSION_WEB) {
                effective.mission_web = None;
            }
            let fields = launch_fields(program, cwd, title, resume, &effective, cols, rows);
            match conn.call("spawn_launch", fields, SPAWN_TIMEOUT) {
                Ok(value) => return parse(value),
                Err(CallError::Failed(err)) => return Err(outdated_host(err)),
                Err(CallError::NotSent) => {}
            }
        }
        Err(TermError::disconnected())
    }

    /// `data` is base64, as it arrives from the UI.
    pub fn write(&self, id: &str, data: &str) -> Result<(), TermError> {
        if base64::decode(data).is_none() {
            return Err(TermError::bad_request());
        }
        self.host_of(id)?.request("write", json!({ "id": id, "data": data }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// A separate operation makes older hosts reject rather than ignore the guard.
    pub fn write_guarded(&self, id: &str, data: &str, owner: &ExpectedOwner) -> Result<(), TermError> {
        if base64::decode(data).is_none() {
            return Err(TermError::bad_request());
        }
        self.host_of(id)?.request("write_guarded", json!({ "id": id, "data": data, "expectedOwner": owner }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Writes `data` only while session `id`'s screen is exactly `screen` (rows as [`Self::screen`] returns them): the
    /// host checks and writes under one lock (bandeja S5). A changed screen is refused with `screen_changed`; a host
    /// built before this operation answers `bad_request`. Either way nothing reaches the program.
    pub fn write_if_screen(&self, id: &str, data: &[u8], screen: &[String]) -> Result<(), TermError> {
        self.host_of(id)?.request("write_if_screen", json!({ "id": id, "data": base64::encode(data), "screen": screen }), REQUEST_TIMEOUT).map(|_| ())
    }

    pub fn write_bytes(&self, id: &str, data: &[u8]) -> Result<(), TermError> {
        self.write(id, &base64::encode(data))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), TermError> {
        self.host_of(id)?.request("resize", json!({ "id": id, "cols": cols, "rows": rows }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Ties the agent now running in console `id` to the Radar session `session_id` (once per run).
    pub fn link(&self, id: &str, session_id: &str) -> Result<(), TermError> {
        self.host_of(id)?.request("link", json!({ "id": id, "sessionId": session_id }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Ends the session's whole process tree. The session stays listed as exited.
    pub fn kill(&self, id: &str) -> Result<(), TermError> {
        self.host_of(id)?.request("kill", json!({ "id": id }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Drops an exited session and its scrollback.
    pub fn forget(&self, id: &str) -> Result<(), TermError> {
        let host = self.host_of(id)?;
        host.attached.lock().unwrap().remove(id);
        host.request("forget", json!({ "id": id }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Starts streaming a session: a snapshot event with the scrollback, then live output.
    pub fn attach(&self, id: &str) -> Result<(), TermError> {
        let host = self.host_of(id)?;
        host.request("attach", json!({ "id": id }), REQUEST_TIMEOUT)?;
        host.attached.lock().unwrap().insert(id.to_string());
        Ok(())
    }

    pub fn detach(&self, id: &str) -> Result<(), TermError> {
        let host = self.host_of(id)?;
        host.attached.lock().unwrap().remove(id);
        host.request("detach", json!({ "id": id }), REQUEST_TIMEOUT).map(|_| ())
    }

    /// The last `lines` (at most 400) lines of a session as plain text.
    pub fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> {
        let lines = lines.min(protocol::MAX_TAIL_LINES);
        let reply = self.host_of(id)?.request("tail", json!({ "id": id, "lines": lines }), REQUEST_TIMEOUT)?;
        parse(reply.get("lines").cloned().unwrap_or(Value::Null))
    }

    /// The rows the session's screen shows now, as the host's own terminal emulator draws them. A host older than this
    /// request refuses it with `bad_request`.
    pub fn screen(&self, id: &str) -> Result<Vec<String>, TermError> {
        let reply = self.host_of(id)?.request("screen", json!({ "id": id }), REQUEST_TIMEOUT)?;
        parse(reply.get("lines").cloned().unwrap_or(Value::Null))
    }

    /// Asks the shared host to exit; refused with `busy` while any session runs.
    pub fn shutdown_host(&self) -> Result<(), TermError> {
        self.inner.request("shutdown", json!({}), REQUEST_TIMEOUT).map(|_| ())
    }

    /// Pid of the shared host this client is connected to, if connected.
    pub fn host_pid(&self) -> Option<u32> {
        self.inner.conn.lock().unwrap().as_ref().filter(|c| !c.dead.load(Ordering::SeqCst)).map(|c| c.host_pid)
    }

    /// Disconnects for good (Radar is closing). Sessions and their hosts keep running.
    pub fn close(&self) {
        self.views.close();
        self.inner.close();
    }
}

/// Call only after the protocol check. Both v2 and build-tag reporting shipped
/// with the extension that restores the selected orchestrator (24d78111).
fn supports_gentle_choices(build: Option<&str>) -> bool {
    build.is_some_and(|id| !id.trim().is_empty())
}

/// The launch capabilities of a host connection: its protocol, build and optional advertised feature list.
#[derive(Clone, Debug)]
struct Capabilities {
    version: u32,
    build: Option<String>,
    features: Option<Vec<String>>,
}

impl Capabilities {
    fn from_conn(conn: &Conn) -> Self {
        Self { version: conn.version, build: conn.build.clone(), features: conn.features.clone() }
    }

    fn same_build(&self) -> bool {
        self.version == PROTOCOL_VERSION && self.build.as_deref() == Some(super::HOST_BUILD_ID)
    }

    /// Whether this host applies `feature`. The same build always does. A host that advertises features is trusted by
    /// that list (so a newer build works too); a host built before the list existed only keeps the old inferences: the
    /// v2 launch baseline and the Gentle Shell handoff inferred from a nonempty build tag.
    fn supports(&self, feature: &str) -> bool {
        if self.version != PROTOCOL_VERSION { return false; }
        if self.build.as_deref() == Some(super::HOST_BUILD_ID) { return true; }
        match &self.features {
            Some(list) => list.iter().any(|name| name == feature),
            None => feature == protocol::HOST_FEATURE_GENTLE_CHOICES && supports_gentle_choices(self.build.as_deref()),
        }
    }
}

fn features_from(result: &Value) -> Option<Vec<String>> {
    result.get("features").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
    })
}

/// Why this host cannot take a launch that must not be degraded: OpenCode needs an advertised feature, Gentle Shell
/// choices need its handoff, and a resume with a permission mode cannot run on a host that would ignore it.
fn hard_launch_blocker(program: &str, options: &protocol::LaunchOptions, caps: &Capabilities) -> Option<TermError> {
    if options.ultracode_effort().is_some() && !caps.supports(protocol::HOST_FEATURE_ULTRACODE_EFFORT) {
        return Some(TermError::host_stale());
    }
    if program == protocol::PROGRAM_OPENCODE && !caps.supports(protocol::HOST_FEATURE_OPENCODE) {
        return Some(TermError::host_build_mismatch());
    }
    if program == protocol::PROGRAM_GENTLE_SHELL
        && (options.model.is_some() || options.effort.is_some() || options.profile.is_some())
        && !caps.supports(protocol::HOST_FEATURE_GENTLE_CHOICES)
    {
        return Some(TermError::host_stale());
    }
    if options.permissions.is_some() && !caps.supports(protocol::HOST_FEATURE_PERMISSIONS) {
        return Some(TermError::host_stale());
    }
    None
}

/// What a launch on this host would leave out: both are non-essential for starting the agent and are never the chosen
/// model, effort or profile.
fn launch_adaptations_for(options: &protocol::LaunchOptions, caps: &Capabilities) -> Vec<protocol::LaunchAdaptation> {
    let mut out = Vec::new();
    if options.shared_cargo_target && !caps.supports(protocol::HOST_FEATURE_SHARED_CARGO) {
        out.push(protocol::LaunchAdaptation::SharedCargoTarget);
    }
    if options.mission_web.is_some() && !caps.supports(protocol::HOST_FEATURE_MISSION_WEB) {
        out.push(protocol::LaunchAdaptation::MissionWeb);
    }
    out
}

/// The one compatibility decision used by preflight and launch notes. `active` is only called when the answer depends
/// on whether the existing host still runs terminals (an idle host is replaced instead of adapted).
fn compatibility_for_host(
    program: &str,
    options: &protocol::LaunchOptions,
    version: u32,
    build: Option<String>,
    features: Option<Vec<String>>,
    mut active: impl FnMut() -> Option<usize>,
) -> protocol::LaunchCompatibility {
    let caps = Capabilities { version, build, features };
    if caps.version != PROTOCOL_VERSION {
        let live = active();
        return if live != Some(0) {
            protocol::LaunchCompatibility { blocker: Some(TermError::host_protocol_mismatch(caps.version, PROTOCOL_VERSION, live)), adaptations: Vec::new() }
        } else {
            protocol::LaunchCompatibility::default()
        };
    }
    let blocker = hard_launch_blocker(program, options, &caps);
    let adaptations = if blocker.is_none() { launch_adaptations_for(options, &caps) } else { Vec::new() };
    if blocker.is_none() && adaptations.is_empty() {
        return protocol::LaunchCompatibility::default();
    }
    if active() == Some(0) {
        return protocol::LaunchCompatibility::default();
    }
    protocol::LaunchCompatibility { blocker, adaptations }
}

impl Drop for TerminalClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, TermError> {
    serde_json::from_value(value).map_err(|_| TermError::internal())
}

enum OpenResult {
    Connected(Arc<Conn>),
    /// Host unreachable, bad token, or an idle outdated host cleanly accepted shutdown.
    Retry,
    /// Host is alive with a mismatched protocol version and cannot be replaced safely.
    Incompatible(TermError),
}

fn handshake_rpc(writer: &mut TcpStream, reader: &mut BufReader<TcpStream>, rid: u64, op: &str) -> Option<Value> {
    let mut frame = json!({ "rid": rid, "op": op }).to_string().into_bytes();
    frame.push(b'\n');
    writer.write_all(&frame).ok()?;
    let reply = protocol::read_frame(reader, MAX_HOST_FRAME).ok()??;
    serde_json::from_slice(&reply).ok()
}

fn count_active_terminals(writer: &mut TcpStream, reader: &mut BufReader<TcpStream>) -> Option<usize> {
    let reply = handshake_rpc(writer, reader, 1, "list")?;
    if reply.get("ok") != Some(&Value::Bool(true)) {
        return None;
    }
    let sessions = reply.get("result")?.as_array()?;
    Some(sessions.iter().filter(|s| s.get("alive").and_then(Value::as_bool) == Some(true)).count())
}

/// How many terminals of the connected host still run; `None` when it did not say.
fn live_terminals(conn: &Conn) -> Option<usize> {
    let sessions: Vec<SessionInfo> = parse(conn.call("list", json!({}), REQUEST_TIMEOUT).ok()?).ok()?;
    Some(sessions.iter().filter(|s| s.alive).count())
}

impl Inner {
    fn new(cfg: ClientConfig, sink: EventSink, existing_only: bool) -> Arc<Self> {
        Arc::new(Inner {
            cfg,
            sink,
            conn: Mutex::new(None),
            connecting: Mutex::new(()),
            attached: Mutex::new(HashSet::new()),
            closed: AtomicBool::new(false),
            existing_only,
        })
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(conn) = self.conn.lock().unwrap().take() {
            conn.mark_dead();
        }
    }

    fn request(self: &Arc<Self>, op: &str, fields: Value, timeout: Duration) -> Result<Value, TermError> {
        let conn = self.connection()?;
        match conn.call(op, fields.clone(), timeout) {
            Ok(v) => Ok(v),
            Err(CallError::Failed(e)) => Err(e),
            // The old connection was already gone: reconnect (restarting the host if it died).
            Err(CallError::NotSent) => match self.connection()?.call(op, fields, timeout) {
                Ok(v) => Ok(v),
                Err(CallError::Failed(e)) => Err(e),
                Err(CallError::NotSent) => Err(TermError::disconnected()),
            },
        }
    }

    /// Launch on the very connection whose capability was checked. Recheck after a failed send instead of using the
    /// ordinary request retry, which may reconnect to another host.
    fn request_feature_launch(self: &Arc<Self>, op: &str, fields: Value, feature: &'static str) -> Result<Value, TermError> {
        for _ in 0..2 {
            let conn = self.ensure_launch_host(|caps| caps.supports(feature)).map_err(|err| {
                if err.code == "host_stale" { TermError::host_build_mismatch() } else { err }
            })?;
            if !Capabilities::from_conn(&conn).supports(feature) {
                return Err(TermError::host_build_mismatch());
            }
            match conn.call(op, fields.clone(), SPAWN_TIMEOUT) {
                Ok(value) => return Ok(value),
                Err(CallError::Failed(err)) => return Err(err),
                Err(CallError::NotSent) => {}
            }
        }
        Err(TermError::disconnected())
    }

    fn live_conn(&self) -> Option<Arc<Conn>> {
        self.conn.lock().unwrap().as_ref().filter(|c| !c.dead.load(Ordering::SeqCst)).cloned()
    }

    fn connection(self: &Arc<Self>) -> Result<Arc<Conn>, TermError> {
        self.connect(self.existing_only)
    }

    fn connect(self: &Arc<Self>, existing_only: bool) -> Result<Arc<Conn>, TermError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(TermError::disconnected());
        }
        if let Some(conn) = self.live_conn() {
            return Ok(conn);
        }
        let _guard = self.connecting.lock().unwrap();
        if let Some(conn) = self.live_conn() {
            return Ok(conn);
        }
        if self.closed.load(Ordering::SeqCst) { return Err(TermError::disconnected()); }
        let conn = self.connect_or_start(existing_only)?;
        // Do not publish a half-restored connection. A timeout restoring the snapshot is not
        // evidence that the session disappeared: keep its subscription for the next handshake.
        let attached: Vec<String> = self.attached.lock().unwrap().iter().cloned().collect();
        for id in attached {
            match conn.call("attach", json!({ "id": id }), REQUEST_TIMEOUT) {
                Ok(_) => {}
                Err(CallError::Failed(e)) if e.code == "not_found" => {
                    self.attached.lock().unwrap().remove(&id);
                }
                Err(err) => {
                    conn.mark_dead();
                    return Err(match err {
                        CallError::NotSent => TermError::disconnected(),
                        CallError::Failed(e) => e,
                    });
                }
            }
        }
        let mut slot = self.conn.lock().unwrap();
        if self.closed.load(Ordering::SeqCst) || conn.dead.load(Ordering::SeqCst) {
            drop(slot);
            conn.mark_dead();
            return Err(TermError::disconnected());
        }
        *slot = Some(conn.clone());
        Ok(conn)
    }

    /// Before a launch: a host from another build is replaced while it runs no session. A host that still runs some is
    /// kept when `accept_busy` accepts its capabilities (the launch can adapt or it supports the advertised features);
    /// otherwise the launch is refused with `host_stale`.
    ///
    /// A host of an older protocol was joined only to show and close its terminals: nothing starts in it, whatever
    /// the launch. Busy, the launch is refused with `host_outdated` and how many terminals it still runs.
    fn ensure_launch_host(self: &Arc<Self>, accept_busy: impl Fn(&Capabilities) -> bool) -> Result<Arc<Conn>, TermError> {
        let conn = self.connection()?;
        let caps = Capabilities::from_conn(&conn);
        let older = caps.version != PROTOCOL_VERSION;
        if older {
            let live = live_terminals(&conn);
            // A view never replaces a host, and a host that runs terminals is never asked to exit.
            if self.existing_only || live != Some(0) {
                return Err(TermError::host_protocol_mismatch(caps.version, PROTOCOL_VERSION, live));
            }
        } else if caps.same_build() || self.existing_only {
            return Ok(conn);
        }
        match conn.call("shutdown", json!({}), REQUEST_TIMEOUT) {
            Ok(_) | Err(CallError::NotSent) => {}
            // A terminal started in it since the count.
            Err(CallError::Failed(err)) if err.code == "busy" && older => return Err(TermError::host_protocol_mismatch(caps.version, PROTOCOL_VERSION, None)),
            Err(CallError::Failed(err)) if err.code == "busy" => return if accept_busy(&caps) { Ok(conn) } else { Err(TermError::host_stale()) },
            Err(CallError::Failed(err)) => return Err(err),
        }
        conn.mark_dead();
        // The old host holds the single-instance lock until its process ends; a host started before that exits at once.
        let gone_by = Instant::now() + Duration::from_secs(3);
        while Instant::now() < gone_by
            && TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], conn.port)), Duration::from_millis(200)).is_ok()
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let fresh = self.connection()?;
        let fresh_caps = Capabilities::from_conn(&fresh);
        if fresh_caps.version != PROTOCOL_VERSION {
            return Err(TermError::host_protocol_mismatch(fresh_caps.version, PROTOCOL_VERSION, live_terminals(&fresh)));
        }
        if fresh_caps.same_build() || accept_busy(&fresh_caps) { Ok(fresh) } else { Err(TermError::host_stale()) }
    }

    /// Before a plain start, which any host of the current protocol may run: a joined host of an older protocol is
    /// replaced while it runs no terminal, and refuses the start while it does (`ensure_launch_host`).
    fn leave_older_host(self: &Arc<Self>) -> Result<(), TermError> {
        if self.connection()?.version == PROTOCOL_VERSION { Ok(()) } else { self.ensure_launch_host(|_| true).map(|_| ()) }
    }

    fn connect_or_start(self: &Arc<Self>, existing_only: bool) -> Result<Arc<Conn>, TermError> {
        let deadline = Instant::now() + CONNECT_DEADLINE;
        let mut launched: Option<Instant> = None;
        loop {
            if let Some(info) = protocol::read_host_info(&super::host_file(&self.cfg.base_dir)) {
                match self.open(&info, existing_only) {
                    OpenResult::Connected(conn) => return Ok(conn),
                    OpenResult::Incompatible(err) => return Err(err),
                    OpenResult::Retry => {}
                }
            }
            if existing_only {
                return Err(TermError::new("unavailable", "Host de terminales no disponible"));
            }
            if Instant::now() >= deadline || self.closed.load(Ordering::SeqCst) {
                return Err(TermError::unavailable());
            }
            if launched.map_or(true, |t| t.elapsed() >= RELAUNCH_AFTER) {
                launch_host(&self.cfg).map_err(|_| TermError::unavailable())?;
                launched = Some(Instant::now());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Connects, authenticates and enforces `PROTOCOL_VERSION`.
    /// Never silently reuses a mismatched host and never kills active terminals: an idle one is asked to exit, a busy
    /// one of an older protocol this client understands is joined so its terminals stay in reach (nothing new starts
    /// in it: `ensure_launch_host`), and any other is refused.
    fn open(self: &Arc<Self>, info: &HostInfo, existing_only: bool) -> OpenResult {
        let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
        let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else { return OpenResult::Retry };
        let _ = stream.set_nodelay(true);
        let Ok(mut writer) = stream.try_clone() else { return OpenResult::Retry };
        let mut hello = json!({ "rid": 0, "op": "hello", "token": info.token }).to_string().into_bytes();
        hello.push(b'\n');
        if writer.write_all(&hello).is_err() { return OpenResult::Retry; }
        if stream.set_read_timeout(Some(Duration::from_secs(3))).is_err() { return OpenResult::Retry; }
        let Ok(read_stream) = stream.try_clone() else { return OpenResult::Retry };
        let mut reader = BufReader::new(read_stream);
        let Ok(Some(frame)) = protocol::read_frame(&mut reader, MAX_HOST_FRAME) else { return OpenResult::Retry };
        let Ok(reply) = serde_json::from_slice::<Value>(&frame) else { return OpenResult::Retry };
        if reply.get("ok") != Some(&Value::Bool(true)) {
            return OpenResult::Retry;
        }
        let remote_version = reply["result"]["version"].as_u64().and_then(|v| u32::try_from(v).ok());
        let mut version = PROTOCOL_VERSION;
        if info.version != PROTOCOL_VERSION || remote_version != Some(PROTOCOL_VERSION) {
            let reported = remote_version.unwrap_or(info.version);
            let mut active = count_active_terminals(&mut writer, &mut reader);
            if !existing_only && active == Some(0) {
                if let Some(shut) = handshake_rpc(&mut writer, &mut reader, 2, "shutdown") {
                    if shut.get("ok") == Some(&Value::Bool(true)) {
                        let _ = stream.shutdown(Shutdown::Both);
                        std::thread::sleep(Duration::from_millis(250));
                        return OpenResult::Retry;
                    }
                    // A terminal started in it since the count.
                    if shut["error"]["code"].as_str() == Some("busy") { active = Some(1); }
                }
            }
            if !protocol::older_host(reported) {
                let _ = stream.shutdown(Shutdown::Both);
                return OpenResult::Incompatible(TermError::host_protocol_mismatch(reported, PROTOCOL_VERSION, active));
            }
            version = reported;
        }
        let host_pid = reply["result"]["pid"].as_u64().unwrap_or(info.pid as u64) as u32;
        let build = reply["result"]["build"].as_str().map(str::to_owned);
        let features = features_from(&reply["result"]);
        if stream.set_read_timeout(None).is_err() { return OpenResult::Retry; }
        let conn = Arc::new(Conn {
            writer: Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_rid: AtomicU64::new(1),
            dead: AtomicBool::new(false),
            host_pid,
            port: info.port,
            build,
            features,
            version,
        });
        let me = self.clone();
        let c = conn.clone();
        std::thread::spawn(move || me.read_loop(c, reader));
        OpenResult::Connected(conn)
    }

    fn read_loop(self: Arc<Self>, conn: Arc<Conn>, mut reader: BufReader<TcpStream>) {
        while let Ok(Some(frame)) = protocol::read_frame(&mut reader, MAX_HOST_FRAME) {
            let Ok(msg) = serde_json::from_slice::<Value>(&frame) else { continue };
            if let Some(rid) = msg.get("rid").and_then(Value::as_u64) {
                let reply = if msg.get("ok") == Some(&Value::Bool(true)) {
                    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
                } else {
                    Err(msg.get("error").cloned().and_then(|e| serde_json::from_value(e).ok()).unwrap_or_else(TermError::internal))
                };
                if let Some(tx) = conn.pending.lock().unwrap().remove(&rid) {
                    let _ = tx.send(reply);
                }
                continue;
            }
            if let Some(event) = to_event(&msg) {
                (self.sink)(event);
            }
        }
        conn.mark_dead();
        // Only the published reader retries. A connection lost *during* restore has no
        // reader of its own to supervise retries, or each failed handshake would add one.
        // Keep the same host and never re-send input, launch a host, or ask one to exit.
        let watching = || !self.closed.load(Ordering::SeqCst) && !self.attached.lock().unwrap().is_empty();
        let mut delay = Duration::from_millis(300);
        while watching() && self.conn.lock().unwrap().as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn)) {
            std::thread::sleep(delay);
            if !watching() { break; }
            match self.connect(true) {
                Ok(restored) => {
                    if let Ok(Ok(list)) = restored.call("list", json!({}), REQUEST_TIMEOUT).map(parse::<Vec<SessionInfo>>) {
                        (self.sink)(TermEvent::List(list));
                    }
                    break;
                }
                Err(e) if e.link_interrupted() => delay = (delay * 2).min(Duration::from_secs(5)),
                Err(_) => break,
            }
        }
    }
}

/// The fields of a `spawn_launch` request: those of `spawn`, the resume id and the chosen model, effort and profile when there are any.
fn launch_fields(program: &str, cwd: &str, title: Option<&str>, resume: Option<&str>, options: &protocol::LaunchOptions, cols: u16, rows: u16) -> Value {
    let mut fields = json!({ "program": program, "cwd": cwd, "title": title, "cols": cols, "rows": rows });
    for (name, value) in [("resume", resume), ("model", options.model.as_deref()), ("effort", options.effort.as_deref()), ("profile", options.profile.as_deref()), ("permissions", options.permissions.as_deref())] {
        if let Some(value) = value {
            fields[name] = json!(value);
        }
    }
    if let Some(LaunchMode::Ultracode) = options.mode {
        // Without an explicit level, v2 hosts already know how to apply the original effort spelling.
        if options.ultracode_effort().is_some() {
            fields["mode"] = json!(LaunchMode::Ultracode);
        } else {
            fields["effort"] = json!(LaunchMode::Ultracode.as_str());
        }
    }
    if options.shared_cargo_target {
        fields["sharedCargoTarget"] = json!(true);
    }
    if let Some(config) = &options.mission_web {
        fields["missionWeb"] = json!(&config.0);
    }
    fields
}

/// A host built before `spawn_launch` answers it with `bad_request`; that is a stale host, not a malformed request.
fn outdated_host(err: TermError) -> TermError {
    if err.code == "bad_request" { TermError::host_outdated() } else { err }
}

fn to_event(msg: &Value) -> Option<TermEvent> {
    let text = |k: &str| msg.get(k).and_then(Value::as_str).map(str::to_string);
    match msg.get("ev")?.as_str()? {
        "output" => Some(TermEvent::Output { id: text("id")?, data: text("data")?, snapshot: false }),
        "snapshot" => Some(TermEvent::Output { id: text("id")?, data: text("data")?, snapshot: true }),
        "exit" => Some(TermEvent::Exit { id: text("id")?, code: msg.get("code").and_then(Value::as_i64) }),
        "sessions" => serde_json::from_value(msg.get("sessions")?.clone()).ok().map(TermEvent::List),
        _ => None,
    }
}

/// Probe an existing host without launching one, with one deadline for the whole handshake.
pub fn probe_host(info: &HostInfo) -> bool {
    let deadline = Instant::now() + Duration::from_millis(300);
    let remaining = || deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
    // A host of an older protocol this client understands is running too: it is joined, and its terminals are listed.
    let understood = |version: u32| version == PROTOCOL_VERSION || protocol::older_host(version);
    if !understood(info.version) { return false; }
    let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
    let Some(timeout) = remaining() else { return false };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else { return false };
    let Some(timeout) = remaining() else { return false };
    if stream.set_write_timeout(Some(timeout)).is_err() { return false; }
    let hello = format!("{}\n", json!({"rid": 0, "op": "hello", "token": info.token}));
    if stream.write_all(hello.as_bytes()).is_err() { return false; }
    let mut bytes = Vec::new();
    loop {
        let Some(timeout) = remaining() else { return false };
        if stream.set_read_timeout(Some(timeout)).is_err() { return false; }
        let mut byte = [0];
        if stream.read_exact(&mut byte).is_err() { return false; }
        if byte[0] == b'\n' { break; }
        bytes.push(byte[0]);
        if bytes.len() > 4096 { return false; }
    }
    let Ok(reply) = serde_json::from_slice::<Value>(&bytes) else { return false };
    reply.get("rid") == Some(&json!(0)) && reply.get("ok") == Some(&json!(true))
        && reply["result"]["pid"] == json!(info.pid)
        && reply["result"]["version"].as_u64().and_then(|v| u32::try_from(v).ok()).is_some_and(understood)
}

/// Name of the host copy for this executable build: changes whenever the exe does.
pub fn host_copy_name(size: u64, modified_nanos: u128) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in size.to_le_bytes().iter().chain(modified_nanos.to_le_bytes().iter()).chain(PROTOCOL_VERSION.to_le_bytes().iter()) {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{HOST_COPY}{:012x}{}", hash & 0xffff_ffff_ffff, crate::platform_paths::exe(""))
}

/// The name `launch_host` gives the copy of `exe` as it is now.
fn host_copy(exe: &Path) -> std::io::Result<String> {
    let meta = std::fs::metadata(exe)?;
    let modified = meta.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    Ok(host_copy_name(meta.len(), modified))
}

/// Copies the executable into `<base>\bin` (once per build) and starts the copy, so
/// rebuilding or replacing Radar never fails because a host is running from it.
fn launch_host(cfg: &ClientConfig) -> std::io::Result<u32> {
    let name = host_copy(&cfg.exe)?;
    let bin = cfg.base_dir.join("bin");
    std::fs::create_dir_all(&bin)?;
    let target = bin.join(&name);
    if !target.is_file() {
        let tmp = bin.join(format!("{name}.{}.tmp", std::process::id()));
        std::fs::copy(&cfg.exe, &tmp)?;
        #[cfg(unix)]
        std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        if std::fs::rename(&tmp, &target).is_err() {
            let _ = std::fs::remove_file(&tmp);
            if !target.is_file() {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "host copy failed"));
            }
        }
    }
    remove_stale_copies(&bin, &name);
    let mut env = detached_host_env(cfg, std::env::vars());
    // Discover the companion beside the original app, not beside its detached copy or on project PATH.
    if let Some(original_bin) = std::fs::canonicalize(&cfg.exe).ok().as_deref().and_then(Path::parent) {
        env.push((super::host::ORIGINAL_BIN_ENV.into(), original_bin.to_string_lossy().into_owned()));
    }
    #[cfg(unix)]
    {
        let low_priority = !env.iter().any(|(key, value)| key == super::host::NORMAL_PRIORITY_ENV && value == "1");
        let args = [OsStr::new(super::HOST_FLAG), OsStr::new(super::host::DETACHED_PRIORITY_FLAG)];
        retry_while_text_busy(|| super::sys::spawn_detached(&target, &args, &env, &cfg.base_dir, low_priority))
    }
    #[cfg(windows)]
    retry_while_text_busy(|| super::sys::spawn_detached(&target, &[OsStr::new(super::HOST_FLAG)], &env, &cfg.base_dir))
}

fn detached_host_env(cfg: &ClientConfig, inherited: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut env: Vec<_> = inherited.filter(|(k, _)| !k.starts_with('=')).collect();
    let mut set = |k: &str, v: &str| {
        env.retain(|(key, _)| !key.eq_ignore_ascii_case(k));
        env.push((k.to_string(), v.to_string()));
    };
    for (k, v) in &cfg.host_env {
        set(k, v);
    }
    set(super::ENV_DIR, &cfg.base_dir.to_string_lossy());
    // Direct API credentials stay in the app. Drop inherited and explicit copies
    // from the environment block before CreateProcessW starts the detached host.
    env.retain(|(key, _)| {
        !key.eq_ignore_ascii_case("ANTHROPIC_API_KEY") && !key.eq_ignore_ascii_case("OPENAI_API_KEY")
            && !key.eq_ignore_ascii_case(super::host::ORIGINAL_BIN_ENV)
    });
    env
}

/// Older host copies are deleted when no host runs from them (a running one stays locked).
fn remove_stale_copies(bin: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(bin) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Without an `.exe` suffix (Unix) the suffix test is empty, so a racing launch's `<copy>.<pid>.tmp` is excluded here.
        if name != keep && name.starts_with(HOST_COPY) && name.ends_with(crate::platform_paths::exe("").as_str()) && !name.ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_start_refused_as_text_file_busy_is_retried_and_any_other_failure_is_not() {
        let mut calls = 0;
        let started = retry_while_text_busy(|| {
            calls += 1;
            if calls < 4 { Err(std::io::Error::from_raw_os_error(26)) } else { Ok(4242) }
        });
        assert_eq!((started.unwrap(), calls), (4242, 4), "busy three times, then it starts");
        let mut calls = 0;
        let refused = retry_while_text_busy::<u32>(|| { calls += 1; Err(std::io::Error::from_raw_os_error(2)) });
        assert_eq!((refused.unwrap_err().raw_os_error(), calls), (Some(2), 1), "a missing program is not retried");
        let mut calls = 0;
        let stuck = retry_while_text_busy::<u32>(|| { calls += 1; Err(std::io::Error::from_raw_os_error(26)) });
        assert_eq!(stuck.unwrap_err().raw_os_error(), Some(26), "a file that stays busy is reported in the end");
        assert!(calls > 4 && calls <= 41, "{calls}");
    }

    #[test]
    fn detached_host_environment_excludes_direct_provider_keys() {
        let pairs = |entries: &[(&str, &str)]| -> Vec<(String, String)> {
            entries.iter().map(|&(key, value)| (key.into(), value.into())).collect()
        };
        let cfg = ClientConfig {
            exe: PathBuf::from("unused.exe"),
            base_dir: PathBuf::from("terminal-test-dir"),
            host_env: pairs(&[
                ("Anthropic_Api_Key", "synthetic-explicit"),
                ("OPENAI_API_KEY", "synthetic-explicit"),
                ("AETHER_TEST_OVERRIDE", "explicit"),
                ("AETHER_TEST_EXPLICIT", "keep"),
                (super::super::ENV_DIR, "ignored"),
            ]),
        };
        let inherited = pairs(&[
            ("ANTHROPIC_API_KEY", "synthetic-inherited"),
            ("openai_api_key", "synthetic-inherited"),
            ("aether_test_override", "inherited"),
            ("AETHER_TEST_INHERITED", "keep"),
            ("OPENAI_API_KEY_FILE", "keep"),
        ]);
        for explicit in [Vec::new(), cfg.host_env.clone()] {
            let cfg = ClientConfig { host_env: explicit, ..cfg.clone() };
            let env = detached_host_env(&cfg, inherited.clone().into_iter());
            for key in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"] {
                assert!(!env.iter().any(|(name, _)| name.eq_ignore_ascii_case(key)), "{key} present");
            }
            let has = |key: &str, value: &str| env.iter().any(|(name, actual)| name == key && actual == value);
            assert!(has("AETHER_TEST_INHERITED", "keep"));
            assert!(has("OPENAI_API_KEY_FILE", "keep"));
            assert!(has(super::super::ENV_DIR, "terminal-test-dir"));
            if !cfg.host_env.is_empty() {
                assert!(has("AETHER_TEST_EXPLICIT", "keep"));
                assert!(has("AETHER_TEST_OVERRIDE", "explicit"));
                assert!(!env.iter().any(|(name, _)| name == "aether_test_override"));
            }
        }
    }

    #[test]
    fn probe_requires_authenticated_matching_hello_and_times_out() {
        use std::io::BufRead;
        for (written, reply, expected) in [
            (PROTOCOL_VERSION, Some(json!({"rid":0,"ok":true,"result":{"pid":42,"version":PROTOCOL_VERSION}})), true),
            // An older host this client still speaks to is running: its terminals are listed.
            (PROTOCOL_VERSION - 1, Some(json!({"rid":0,"ok":true,"result":{"pid":42,"version":PROTOCOL_VERSION-1}})), true),
            (PROTOCOL_VERSION, Some(json!({"rid":0,"ok":true,"result":{"pid":43,"version":PROTOCOL_VERSION}})), false),
            (PROTOCOL_VERSION, Some(json!({"rid":0,"ok":true,"result":{"pid":42,"version":PROTOCOL_VERSION+1}})), false),
            (PROTOCOL_VERSION, Some(json!({"rid":1,"ok":true,"result":{"pid":42,"version":PROTOCOL_VERSION}})), false),
            (PROTOCOL_VERSION, Some(json!({"rid":0,"ok":false})), false),
            (PROTOCOL_VERSION, None, false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let info = HostInfo { pid: 42, port: listener.local_addr().unwrap().port(), token: "test-token".into(), version: written };
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"rid":0,"op":"hello","token":"test-token"}));
                if let Some(reply) = reply { writeln!(stream, "{reply}").unwrap(); }
                else { std::thread::sleep(Duration::from_millis(500)); }
            });
            let start = Instant::now();
            assert_eq!(probe_host(&info), expected);
            assert!(start.elapsed() < Duration::from_secs(2));
            server.join().unwrap();
        }
    }

    #[test]
    fn events_map_to_their_names_and_payloads() {
        let out = to_event(&json!({"ev": "output", "id": "a", "data": "aGk="})).unwrap();
        assert_eq!(out, TermEvent::Output { id: "a".into(), data: "aGk=".into(), snapshot: false });
        assert_eq!(out.name(), "term-output");
        assert_eq!(out.payload(), json!({"id": "a", "data": "aGk=", "snapshot": false}));

        let snap = to_event(&json!({"ev": "snapshot", "id": "a", "data": ""})).unwrap();
        assert_eq!(snap.payload()["snapshot"], true);

        let exit = to_event(&json!({"ev": "exit", "id": "a", "code": 1})).unwrap();
        assert_eq!((exit.name(), exit.payload()), ("term-exit", json!({"id": "a", "code": 1})));

        let list = to_event(&json!({"ev": "sessions", "sessions": [{
            "id": "a", "program": "test-shell", "title": "t", "cwd": "C:\\", "linkedSessionId": null,
            "startedMs": 5, "alive": true, "exitCode": null
        }]})).unwrap();
        assert_eq!(list.name(), "term-list");
        assert_eq!(list.payload()[0]["linkedSessionId"], Value::Null);
        assert_eq!(list.payload()[0]["startedMs"], 5);

        assert!(to_event(&json!({"ev": "nonsense"})).is_none());
        assert!(to_event(&json!({"ev": "output", "id": "a"})).is_none());
    }

    #[test]
    fn a_launch_request_carries_the_model_and_effort_only_when_chosen() {
        let both = protocol::LaunchOptions { model: Some("claude-opus-5-5".into()), effort: Some("high".into()), profile: None, ..Default::default() };
        assert_eq!(
            launch_fields("claude", "C:\\w", Some("t"), Some("abcdefgh"), &both, 120, 30),
            json!({"program": "claude", "cwd": "C:\\w", "title": "t", "cols": 120, "rows": 30, "resume": "abcdefgh", "model": "claude-opus-5-5", "effort": "high"})
        );
        // A profile travels by name only; the host resolves its model.
        let profile = protocol::LaunchOptions { profile: Some("work".into()), ..Default::default() };
        assert_eq!(
            launch_fields("gentle-shell", "C:\\w", None, None, &profile, 80, 24),
            json!({"program": "gentle-shell", "cwd": "C:\\w", "title": null, "cols": 80, "rows": 24, "profile": "work"})
        );
        assert!(!profile.is_empty());
        let none = protocol::LaunchOptions::default();
        assert_eq!(launch_fields("codex", "C:\\w", None, None, &none, 80, 24), json!({"program": "codex", "cwd": "C:\\w", "title": null, "cols": 80, "rows": 24}));
    }

    #[test]
    fn an_old_host_rejecting_the_launch_operation_is_reported_as_outdated_and_other_errors_pass_through() {
        assert_eq!(outdated_host(TermError::bad_request()), TermError::host_outdated());
        for other in [TermError::program_missing(), TermError::bad_launch(), TermError::launch_unsupported(), TermError::timeout()] {
            assert_eq!(outdated_host(other.clone()), other);
        }
    }

    #[test]
    fn the_stale_sweep_removes_old_host_copies_and_spares_a_racing_copy_and_other_files() {
        let bin = std::env::temp_dir().join(format!("host-sweep-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&bin).unwrap();
        let ext = crate::platform_paths::exe("");
        let (keep, old) = (format!("agent-radar-host-aaaaaaaaaaaa{ext}"), format!("agent-radar-host-bbbbbbbbbbbb{ext}"));
        let (temp, other) = (format!("{keep}.4242.tmp"), "notes.txt".to_owned());
        for name in [&keep, &old, &temp, &other] { std::fs::write(bin.join(name), b"x").unwrap(); }
        remove_stale_copies(&bin, &keep);
        let left: std::collections::BTreeSet<_> = std::fs::read_dir(&bin).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, [keep, temp, other].into_iter().collect(), "only the old copy goes; a racing launch's temp file stays");
        let _ = std::fs::remove_dir_all(&bin);
    }

    #[test]
    fn host_copy_name_changes_with_the_build() {
        let a = host_copy_name(100, 1);
        assert_eq!(a, host_copy_name(100, 1));
        assert_ne!(a, host_copy_name(101, 1));
        assert_ne!(a, host_copy_name(100, 2));
        let suffix = crate::platform_paths::exe("");
        assert!(a.starts_with("agent-radar-host-") && a.ends_with(&suffix));
        assert_eq!(a.len(), "agent-radar-host-".len() + 12 + suffix.len());
    }

    #[test]
    fn existing_view_never_launches_a_missing_host() {
        let dir = std::env::temp_dir().join(format!("aether-view-missing-{}", uuid::Uuid::new_v4()));
        let cfg = ClientConfig { exe: PathBuf::from("not-an-executable"), base_dir: dir.clone(), host_env: vec![] };
        let view = TerminalClient::existing(cfg, Arc::new(|_| {}));
        let start = Instant::now();
        assert_eq!(view.attach("existing-id").unwrap_err().code, "unavailable");
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(!dir.exists());
    }

    #[test]
    fn closed_client_never_starts_a_host() {
        let dir = std::env::temp_dir().join(format!("radar-term-closed-{}", uuid::Uuid::new_v4()));
        let cfg = ClientConfig { exe: PathBuf::from("C:\\does-not-exist.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        client.close();
        assert_eq!(client.list().unwrap_err().code, "disconnected");
        assert!(!dir.exists());
    }

    #[test]
    fn unstartable_host_is_reported_as_unavailable() {
        let dir = std::env::temp_dir().join(format!("radar-term-missing-{}", uuid::Uuid::new_v4()));
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let err = client.list().unwrap_err();
        assert_eq!(err, TermError::unavailable());
        assert!(!err.message.contains("missing"), "no raw OS detail in messages");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_base64_input_is_rejected_before_contacting_the_host() {
        let dir = std::env::temp_dir().join(format!("radar-term-b64-{}", uuid::Uuid::new_v4()));
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        assert_eq!(client.write("x", "not base64!").unwrap_err().code, "bad_request");
        assert!(!dir.exists());
    }

    /// A host that speaks the protocol from another build: its `hello` carries `build` (or none, like a host built before
    /// it was reported), it answers `shutdown` with `busy` while `busy` is set, and it records every operation it gets.
    struct FakeHost {
        dir: PathBuf,
        ops: Arc<Mutex<Vec<String>>>,
        requests: Arc<Mutex<Vec<Value>>>,
    }

    impl FakeHost {
        fn start(build: Option<&str>, busy: bool) -> Self {
            Self::start_with_replacement(build, busy, false)
        }

        fn start_with_replacement(build: Option<&str>, busy: bool, replace: bool) -> Self {
            Self::start_config(build, busy, replace, PROTOCOL_VERSION)
        }

        fn start_with_protocol(build: Option<&str>, busy: bool, version: u32) -> Self {
            Self::start_config(build, busy, false, version)
        }

        fn start_config(build: Option<&str>, busy: bool, replace: bool, version: u32) -> Self {
            Self::start_full(build, busy, replace, version, None)
        }

        /// A host of another build that advertises the optional launch features it applies in `hello`.
        fn start_advertising(build: &str, busy: bool, features: &[&str]) -> Self {
            Self::start_full(Some(build), busy, false, PROTOCOL_VERSION, Some(features.iter().map(|f| (*f).to_owned()).collect()))
        }

        fn start_full(build: Option<&str>, busy: bool, replace: bool, version: u32, features: Option<Vec<String>>) -> Self {
            let dir = std::env::temp_dir().join(format!("radar-term-fake-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let info = HostInfo { pid: 4242, port, token: "ab".repeat(32), version };
            protocol::write_host_info(&super::super::host_file(&dir), &info).unwrap();
            let ops = Arc::new(Mutex::new(Vec::new()));
            let requests = Arc::new(Mutex::new(Vec::new()));
            let (seen, seen_requests, build) = (ops.clone(), requests.clone(), build.map(str::to_owned));
            let replacement = replace.then(|| std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap());
            let replacement_info = replacement.as_ref().map(|next| HostInfo { port: next.local_addr().unwrap().port(), ..info });
            let host_file = super::super::host_file(&dir);
            std::thread::spawn(move || {
                let serve = |listener: std::net::TcpListener, build: Option<&str>, busy: bool, next: Option<HostInfo>, features: Option<&[String]>| {
                    for stream in listener.incoming().flatten() {
                        let Ok(mut writer) = stream.try_clone() else { continue };
                        let mut reader = BufReader::new(stream);
                        while let Ok(Some(frame)) = protocol::read_frame(&mut reader, protocol::MAX_FRAME) {
                            let request: Value = serde_json::from_slice(&frame).unwrap();
                            let op = request["op"].as_str().unwrap_or_default().to_owned();
                            seen.lock().unwrap().push(op.clone());
                            seen_requests.lock().unwrap().push(request.clone());
                            let hello = match features {
                                Some(features) => json!({"pid": 4242, "version": version, "build": build, "features": features}),
                                None => json!({"pid": 4242, "version": version, "build": build}),
                            };
                            let reply = match op.as_str() {
                                "hello" => json!({"ok": true, "result": hello}),
                                "list" if busy => json!({"ok": true, "result": one_live_terminal()}),
                                "list" => json!({"ok": true, "result": []}),
                                "shutdown" if busy => json!({"ok": false, "error": TermError::busy()}),
                                "spawn" | "spawn_launch" => json!({"ok": true, "result": {"id": "fake-1", "linkedSessionId": null}}),
                                _ => json!({"ok": true, "result": null}),
                            };
                            let mut line = json!({"rid": request["rid"], "ok": reply["ok"], "result": reply["result"], "error": reply["error"]}).to_string();
                            line.push('\n');
                            if let Some(next) = next.as_ref().filter(|_| op == "shutdown" && !busy) {
                                protocol::write_host_info(&host_file, next).unwrap();
                                let _ = writer.write_all(line.as_bytes());
                                return;
                            }
                            if writer.write_all(line.as_bytes()).is_err() { break; }
                        }
                    }
                };
                serve(listener, build.as_deref(), busy, replacement_info, features.as_deref());
                if let Some(next) = replacement { serve(next, Some(super::super::HOST_BUILD_ID), false, None, None); }
            });
            FakeHost { dir, ops, requests }
        }

        fn client(&self) -> TerminalClient {
            let cfg = ClientConfig { exe: self.dir.join("missing.exe"), base_dir: self.dir.clone(), host_env: vec![] };
            TerminalClient::new(cfg, Arc::new(|_| {}))
        }

        fn ops(&self) -> Vec<String> { self.ops.lock().unwrap().clone() }
        fn requests(&self) -> Vec<Value> { self.requests.lock().unwrap().clone() }
    }

    impl Drop for FakeHost {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
    }

    fn chosen(model: Option<&str>, profile: Option<&str>) -> protocol::LaunchOptions {
        protocol::LaunchOptions { model: model.map(str::to_owned), profile: profile.map(str::to_owned), ..Default::default() }
    }

    #[test]
    fn a_cloud_view_asks_nothing_of_a_busy_host_from_another_build() {
        let host = FakeHost::start(None, true);
        let client = host.client();
        let run = Some("0123456789abcdef0123456789abcdef");
        for options in [chosen(None, None), chosen(Some("model"), None)] {
            let err = client.spawn_launch("cloud", "C:\\w", None, run, &options, 80, 24).unwrap_err();
            assert_eq!(err.code, "launch_unsupported");
        }
        assert!(host.ops().is_empty());
        // Its own host cannot start here (the executable is missing), and the shared one does not stand in for it.
        assert_eq!(client.spawn_resume("cloud", "C:\\w", None, run, 80, 24).unwrap_err(), TermError::unavailable());
        assert_eq!(client.spawn("cloud", "C:\\w", None, 80, 24).unwrap_err(), TermError::bad_resume());
        assert!(host.ops().iter().all(|op| op == "hello" || op == "list"), "{:?}", host.ops());
    }

    #[test]
    fn opencode_refuses_busy_same_protocol_stale_host_before_preflight_or_spawn_can_use_it() {
        let program = protocol::PROGRAM_OPENCODE;
        let path = "C:\\w";
        let host = FakeHost::start(None, true);
        let client = host.client();
        for options in [chosen(None, None), chosen(Some("opencode/beam-free"), None)] {
            let err = client.preflight_launch(program, &options).unwrap_err();
            assert_eq!(err.code, "host_build_mismatch");
        }
        assert_eq!(host.ops(), ["hello", "list", "hello", "list"]);
        let plain = client.spawn(program, path, None, 80, 24).unwrap_err();
        let model = client.spawn_launch(program, path, None, None, &chosen(Some("opencode/beam-free"), None), 80, 24).unwrap_err();
        assert_eq!(plain, model);
        assert_eq!(plain.code, "host_build_mismatch");
        assert_eq!(host.ops(), ["hello", "list", "hello", "list", "hello", "shutdown", "shutdown"]);
        assert_eq!(client.preflight_launch(program, &chosen(None, None)).unwrap_err(), plain);
        assert_eq!(host.ops().last().map(String::as_str), Some("list"));
    }

    #[test]
    fn opencode_replaces_idle_same_protocol_stale_host_before_plain_or_chosen_spawn() {
        for (model, op) in [(None, "spawn"), (Some("opencode/beam-free"), "spawn_launch")] {
            let host = FakeHost::start_with_replacement(Some("another-build"), false, true);
            let client = host.client();
            let program = protocol::PROGRAM_OPENCODE;
            let options = chosen(model, None);
            assert!(client.preflight_launch(program, &options).is_ok());
            assert_eq!(host.ops(), ["hello", "list"]);
            let spawned = client.spawn_launch(program, "C:\\w", None, None, &options, 80, 24).unwrap();
            assert_eq!(spawned.id, "fake-1");
            assert_eq!(host.ops(), ["hello", "list", "hello", "shutdown", "hello", op]);
        }
    }

    #[test]
    fn a_busy_untagged_or_older_protocol_host_refuses_gentle_shell_choices_without_starting_or_stopping_it() {
        for (build, version, options) in [(None, PROTOCOL_VERSION, chosen(Some("antigravity/gemini-4-neon"), None)),
            (Some(""), PROTOCOL_VERSION, chosen(None, Some("solo-gemini"))),
            (Some("pre-v2-build"), 1, chosen(Some("antigravity/gemini-4-neon"), Some("solo-gemini")))] {
            let host = FakeHost::start_with_protocol(build, true, version);
            let client = host.client();
            let preflight = client.preflight_launch(protocol::PROGRAM_GENTLE_SHELL, &options).unwrap_err();
            assert!(matches!(preflight.code.as_str(), "host_stale" | "host_outdated"), "{build:?} {version} {options:?}: {preflight:?}");
            let err = client.spawn_launch(protocol::PROGRAM_GENTLE_SHELL, "C:\\w", None, None, &options, 80, 24).unwrap_err();
            assert!(matches!(err.code.as_str(), "host_stale" | "host_outdated"), "{build:?} {version} {options:?}: {err:?}");
            assert!(!host.ops().iter().any(|op| op == "spawn_launch" || op == "shutdown"), "ops: {:?}", host.ops());
        }
    }

    #[test]
    fn a_busy_host_of_another_build_never_resumes_a_session_with_other_permissions() {
        // It would read the request, ignore the field it does not know and resume with the user's default mode.
        let host = FakeHost::start(Some("another-build"), true);
        let options = protocol::LaunchOptions { permissions: Some("manual".into()), ..Default::default() };
        let err = host.client().spawn_launch("claude", "C:\\w", None, Some("0123456789abcdef"), &options, 80, 24).unwrap_err();
        assert_eq!(err, TermError::host_stale());
        assert_eq!(host.ops(), ["hello", "shutdown"]);
        assert_eq!(launch_fields("claude", "C:\\w", None, Some("0123456789abcdef"), &options, 80, 24)["permissions"], "manual");
    }

    #[test]
    fn the_host_must_support_the_chosen_ultracode_level_but_swarm_is_delivered_with_the_task() {
        let options = protocol::LaunchOptions {
            mode: Some(LaunchMode::Ultracode), effort: Some("low".into()), ..chosen(Some("claude-opus-5-6"), None)
        };
        let old = FakeHost::start(Some("another-build"), true);
        let client = old.client();
        assert_eq!(client.preflight_launch("claude", &options).unwrap_err(), TermError::host_stale());
        assert_eq!(client.spawn_launch("claude", "C:\\w", None, None, &options, 80, 24).unwrap_err(), TermError::host_stale());
        assert!(!old.ops().iter().any(|op| op == "spawn_launch"));

        let host = FakeHost::start_advertising("newer-build", true, &[protocol::HOST_FEATURE_ULTRACODE_EFFORT]);
        host.client().spawn_launch("claude", "C:\\w", None, None, &options, 80, 24).unwrap();
        let request = host.requests().into_iter().find(|r| r["op"] == "spawn_launch").unwrap();
        assert_eq!(protocol::LaunchOptions::from_request(&request).unwrap(), options);

        let default_level = protocol::LaunchOptions { effort: None, ..options };
        let fields = launch_fields("claude", "C:\\w", None, None, &default_level, 80, 24);
        assert!(fields.get("mode").is_none());
        assert_eq!(fields["effort"], "ultracode");
        let swarm = protocol::LaunchOptions { mode: Some(LaunchMode::Swarm), ..chosen(Some("gemini-4-neon-low"), None) };
        let fields = launch_fields("agy", "C:\\w", None, None, &swarm, 80, 24);
        assert!(fields.get("mode").is_none() && fields.get("effort").is_none());
        assert_eq!(fields["model"], "gemini-4-neon-low");
    }

    #[test]
    fn a_busy_host_of_another_build_still_starts_programs_that_take_the_choice_on_their_command_line() {
        let host = FakeHost::start(Some("another-build"), true);
        let started = host.client().spawn_launch("codex", "C:\\w", None, None, &chosen(Some("gpt-6"), None), 80, 24).unwrap();
        assert_eq!(started.id, "fake-1");
        assert_eq!(host.ops(), ["hello", "shutdown", "spawn_launch"]);
    }

    #[test]
    fn a_busy_host_of_another_build_adapts_a_mission_and_keeps_model_and_effort() {
        use crate::aether::mission_web::LaunchConfig;
        use crate::assistant::actions::{launch, Terminals};
        struct Link(TerminalClient);
        impl Terminals for Link {
            fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.0.list() }
            fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { unreachable!() }
            fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { unreachable!() }
            fn kill(&self, _: &str) -> Result<(), TermError> { unreachable!() }
            fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { unreachable!() }
            fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { panic!("lost launch options") }
            fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &protocol::LaunchOptions) -> Result<String, TermError> {
                self.0.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
            }
        }
        let host = FakeHost::start(Some("older-build"), true);
        let link = Link(host.client());
        let options = protocol::LaunchOptions {
            model: Some("claude-opus-5-6".into()), effort: Some("high".into()),
            mission_web: Some(protocol::MissionWeb(LaunchConfig::Blocked)),
            shared_cargo_target: true, ..Default::default()
        };
        let compat = link.0.launch_compatibility("claude", &options);
        assert_eq!(compat.blocker, None);
        assert_eq!(compat.adaptations, [protocol::LaunchAdaptation::SharedCargoTarget, protocol::LaunchAdaptation::MissionWeb]);
        let (id, without_shared) = launch::start_noted(&link, "claude", "C:\\w", "t", &options).unwrap();
        assert_eq!((id.as_str(), without_shared), ("fake-1", true));
        let launches: Vec<_> = host.requests().into_iter().filter(|r| r["op"] == "spawn_launch").collect();
        assert_eq!(launches.len(), 1, "one launch after the shared-Cargo retry");
        assert_eq!(launches[0]["model"], "claude-opus-5-6");
        assert_eq!(launches[0]["effort"], "high");
        assert!(launches[0].get("missionWeb").is_none(), "an older host never receives a field it would ignore");
        assert!(launches[0].get("sharedCargoTarget").is_none());
        assert!(!host.ops().iter().any(|op| op == "kill"), "the open terminals are never touched");
        assert_eq!(link.list().unwrap().iter().filter(|s| s.alive).count(), 1);
    }

    #[test]
    fn a_busy_host_of_another_build_that_advertises_its_features_takes_the_whole_launch() {
        use crate::aether::mission_web::LaunchConfig;
        let host = FakeHost::start_advertising("newer-build", true, protocol::HOST_FEATURES);
        let client = host.client();
        let options = protocol::LaunchOptions {
            model: Some("claude-opus-5-6".into()), effort: Some("high".into()),
            mission_web: Some(protocol::MissionWeb(LaunchConfig::Blocked)),
            shared_cargo_target: true, ..Default::default()
        };
        let compat = client.launch_compatibility("claude", &options);
        assert_eq!(compat.blocker, None);
        assert!(compat.adaptations.is_empty(), "a host that applies every feature needs no adaptation: {compat:?}");
        let started = client.spawn_launch("claude", "C:\\w", None, None, &options, 80, 24).unwrap();
        assert_eq!(started.id, "fake-1");
        let launch = host.requests().into_iter().find(|r| r["op"] == "spawn_launch").unwrap();
        assert_eq!(launch["model"], "claude-opus-5-6");
        assert_eq!(launch["effort"], "high");
        assert_eq!(launch["sharedCargoTarget"], true);
        assert_eq!(launch["missionWeb"], json!({"kind": "blocked"}));
        assert_eq!(host.ops(), ["hello", "hello", "shutdown", "spawn_launch"]);
    }

    #[test]
    fn an_idle_host_of_another_build_announces_no_adaptation_and_is_not_asked_to_exit_by_preflight() {
        use crate::aether::mission_web::LaunchConfig;
        let host = FakeHost::start(Some("older-build"), false);
        let options = protocol::LaunchOptions {
            mission_web: Some(protocol::MissionWeb(LaunchConfig::Blocked)), shared_cargo_target: true, ..Default::default()
        };
        let compat = host.client().launch_compatibility("claude", &options);
        assert_eq!(compat, protocol::LaunchCompatibility::default());
        assert!(!host.ops().iter().any(|op| op == "shutdown"), "{:?}", host.ops());
    }

    #[test]
    fn preflight_reports_a_permission_mode_the_busy_host_would_ignore_before_any_launch() {
        let host = FakeHost::start(Some("older-build"), true);
        let options = protocol::LaunchOptions { permissions: Some("manual".into()), ..Default::default() };
        let err = host.client().preflight_launch("claude", &options).unwrap_err();
        assert_eq!(err, TermError::host_stale());
        assert!(!host.ops().iter().any(|op| op == "shutdown" || op == "spawn_launch"), "{:?}", host.ops());
    }

    #[test]
    fn a_busy_newer_host_advertising_opencode_accepts_a_chosen_model() {
        let host = FakeHost::start_advertising("newer-build", true, &[protocol::HOST_FEATURE_OPENCODE]);
        let client = host.client();
        let options = chosen(Some("opencode/beam-free"), None);
        assert!(client.preflight_launch(protocol::PROGRAM_OPENCODE, &options).is_ok());
        let started = client.spawn_launch(protocol::PROGRAM_OPENCODE, "C:\\w", None, None, &options, 80, 24).unwrap();
        assert_eq!(started.id, "fake-1");
        let launch = host.requests().into_iter().find(|r| r["op"] == "spawn_launch").unwrap();
        assert_eq!(launch["model"], "opencode/beam-free");
    }

    #[test]
    fn preflight_launch_detects_busy_stale_host_before_creating_worktrees_without_sending_shutdown() {
        let host = FakeHost::start(None, true);
        let gs_profile = chosen(None, Some("codex-only"));
        let err = host.client().preflight_launch(protocol::PROGRAM_GENTLE_SHELL, &gs_profile).unwrap_err();
        assert_eq!(err, TermError::host_stale());
        // Read-only check: must never send shutdown or spawn_launch.
        assert!(!host.ops().iter().any(|op| op == "shutdown"), "ops: {:?}", host.ops());
        assert!(!host.ops().iter().any(|op| op == "spawn_launch"), "ops: {:?}", host.ops());
        // Programs that take model on argv (like claude/codex) or plain Gentle Shell without profile/model pass preflight.
        assert!(host.client().preflight_launch("claude", &chosen(Some("claude-opus-5-5"), None)).is_ok());
        assert!(host.client().preflight_launch(protocol::PROGRAM_GENTLE_SHELL, &protocol::LaunchOptions::default()).is_ok());
        // Repeated probes must close their temporary sockets cleanly without exhausting client slots.
        for _ in 0..8 {
            assert_eq!(host.client().preflight_launch(protocol::PROGRAM_GENTLE_SHELL, &gs_profile).unwrap_err(), TermError::host_stale());
        }
    }

    #[test]
    fn busy_prechange_v2_host_uses_live_connection_and_receives_exact_model_effort_and_profile() {
        for options in [protocol::LaunchOptions { profile: Some("solo-gemini".into()), ..Default::default() },
            protocol::LaunchOptions { effort: Some("high".into()), ..Default::default() },
            protocol::LaunchOptions { model: Some("antigravity/gemini-4-neon".into()), effort: Some("high".into()), ..Default::default() },
            protocol::LaunchOptions { model: Some("antigravity/gemini-4-neon".into()), effort: Some("medium".into()), profile: Some("solo-gemini".into()), ..Default::default() }] {
            let host = FakeHost::start(Some("pre-change-v2-build"), true);
            let client = host.client();
            client.list().unwrap(); // Keep the live host connection through preflight and the launch.
            assert!(client.preflight_launch(protocol::PROGRAM_GENTLE_SHELL, &options).is_ok());
            let started = client.spawn_launch(protocol::PROGRAM_GENTLE_SHELL, "C:\\w", None, None, &options, 80, 24).unwrap();
            assert_eq!(started.id, "fake-1");
            assert!(!host.ops().iter().any(|op| op == "shutdown"), "the compatible busy host remains untouched");
            assert_eq!(host.ops(), ["hello", "list", "spawn_launch"], "the launch uses the connection retained through preflight");
            let launch = host.requests().into_iter().find(|r| r["op"] == "spawn_launch").unwrap();
            assert_eq!(launch["program"], protocol::PROGRAM_GENTLE_SHELL);
            assert_eq!(launch["cwd"], "C:\\w");
            assert_eq!(launch.get("model").and_then(Value::as_str), options.model.as_deref());
            assert_eq!(launch.get("effort").and_then(Value::as_str), options.effort.as_deref());
            assert_eq!(launch.get("profile").and_then(Value::as_str), options.profile.as_deref());
        }
    }

    #[test]
    fn shared_cargo_retry_sends_one_gentle_launch_without_losing_choices_or_live_sessions() {
        use crate::assistant::actions::{launch, Terminals};
        struct Link(TerminalClient);
        impl Terminals for Link {
            fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.0.list() }
            fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { unreachable!() }
            fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { unreachable!() }
            fn kill(&self, _: &str) -> Result<(), TermError> { unreachable!() }
            fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { unreachable!() }
            fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { panic!("lost launch options") }
            fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &protocol::LaunchOptions) -> Result<String, TermError> {
                self.0.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
            }
        }
        let host = FakeHost::start(Some("pre-change-v2-build"), true);
        let link = Link(host.client());
        let mut options = chosen(Some("antigravity/gemini-4-neon"), Some("solo-gemini"));
        options.effort = Some("high".into());
        options.shared_cargo_target = true;
        let program = protocol::PROGRAM_GENTLE_SHELL;
        link.0.preflight_launch(program, &options).unwrap();
        let previous = link.list().unwrap();
        let (id, without_shared_cargo) = launch::start_noted(&link, program, "C:\\w", "test", &options).unwrap();
        assert!(without_shared_cargo && id == "fake-1");
        assert!(link.list().unwrap().iter().any(|s| s.alive && s.id == previous[0].id));
        let requests = host.requests();
        let launches: Vec<_> = requests.iter().filter(|r| r["op"] == "spawn_launch").collect();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0]["profile"], "solo-gemini");
        assert_eq!(launches[0]["model"], "antigravity/gemini-4-neon");
        assert_eq!(launches[0]["effort"], "high");
        assert!(launches[0].get("sharedCargoTarget").is_none());
        assert!(!host.ops().iter().any(|op| op == "shutdown" || op == "kill"));
    }

    #[test]
    fn a_host_of_this_build_is_used_as_it_is() {
        let host = FakeHost::start(Some(super::super::HOST_BUILD_ID), false);
        let options = chosen(Some("antigravity/gemini-4-neon"), Some("solo-gemini"));
        let started = host.client().spawn_launch(protocol::PROGRAM_GENTLE_SHELL, "C:\\w", None, None, &options, 80, 24).unwrap();
        assert_eq!(started.id, "fake-1");
        assert_eq!(host.ops(), ["hello", "spawn_launch"], "no step-down request for a current host");
    }

    #[test]
    fn a_plain_start_never_asks_a_host_of_another_build_to_step_down() {
        let host = FakeHost::start(Some("another-build"), false);
        let client = host.client();
        let _ = client.spawn("gentle-shell", "C:\\w", None, 80, 24);
        let _ = client.spawn_launch("gentle-shell", "C:\\w", None, None, &protocol::LaunchOptions::default(), 80, 24);
        assert_eq!(host.ops(), ["hello", "spawn", "spawn"]);
    }

    fn spawn_mock_host(
        dir: &Path,
        info_version: u32,
        hello_version: u32,
        sessions: Value,
        shutdown_reply: Option<Value>,
        remove_host_on_shutdown: bool,
    ) -> (Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>) {
        use std::io::BufRead;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::fs::create_dir_all(dir).unwrap();
        let host_path = super::super::host_file(dir);
        protocol::write_host_info(&host_path, &HostInfo {
            pid: 4242,
            port,
            token: "mock-token".into(),
            version: info_version,
        }).unwrap();
        let ops = Arc::new(Mutex::new(Vec::<String>::new()));
        let ops_bg = ops.clone();
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let Ok(req) = serde_json::from_str::<Value>(&line) else { break };
                let rid = req.get("rid").cloned().unwrap_or(Value::Null);
                let op = req.get("op").and_then(Value::as_str).unwrap_or("").to_string();
                ops_bg.lock().unwrap().push(op.clone());
                let reply = match op.as_str() {
                    "hello" => json!({"rid": rid, "ok": true, "result": {"pid": 4242, "version": hello_version}}),
                    "list" => json!({"rid": rid, "ok": true, "result": sessions}),
                    "kill" => json!({"rid": rid, "ok": true, "result": null}),
                    "shutdown" => {
                        if remove_host_on_shutdown {
                            let _ = std::fs::remove_file(&host_path);
                        }
                        let mut r = shutdown_reply.clone().unwrap_or_else(|| json!({"ok": true, "result": null}));
                        r["rid"] = rid;
                        r
                    }
                    _ => json!({"rid": rid, "ok": false, "error": TermError::bad_request()}),
                };
                // A host that refused to exit keeps serving.
                let exited = op == "shutdown" && reply["ok"] == json!(true);
                if writeln!(stream, "{reply}").is_err() { break; }
                if exited { break; }
            }
        });
        (ops, handle)
    }

    fn one_live_terminal() -> Value {
        json!([{
            "id": "s1", "program": "claude", "title": "t", "cwd": "C:\\", "linkedSessionId": null,
            "startedMs": 5, "alive": true, "exitCode": null
        }])
    }

    fn refuses_to_exit() -> Option<Value> { Some(json!({"ok": false, "error": TermError::busy()})) }

    /// 2026-11-25: a host left from before the protocol went from v1 to v2 ran four agents, and the new AETHER refused
    /// to connect to it: its terminals were not listed and could not be closed, while every launch asked to close them.
    #[test]
    fn a_busy_host_of_an_older_protocol_is_joined_so_its_terminals_are_listed_and_can_be_closed() {
        let dir = std::env::temp_dir().join(format!("radar-term-old-busy-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION - 1;
        let (ops, server) = spawn_mock_host(&dir, old_ver, old_ver, one_live_terminal(), refuses_to_exit(), false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let sessions = client.list().unwrap();
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s1"]);
        let seen = ops.lock().unwrap().clone();
        assert!(!seen.iter().any(|op| op == "shutdown" || op == "kill"), "joining never ends a terminal or its host: {seen:?}");
        client.kill("s1").unwrap();
        client.close();
        let _ = server.join();
        assert!(ops.lock().unwrap().iter().any(|op| op == "kill"), "the user's own close reaches the old host");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_new_starts_in_a_busy_host_of_an_older_protocol_and_the_refusal_counts_its_terminals() {
        let dir = std::env::temp_dir().join(format!("radar-term-old-spawn-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION - 1;
        let (ops, server) = spawn_mock_host(&dir, old_ver, old_ver, one_live_terminal(), refuses_to_exit(), false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let plain = client.spawn("claude", "C:\\w", None, 80, 24).unwrap_err();
        let with_model = client.spawn_launch("codex", "C:\\w", None, None, &chosen(Some("gpt-6"), None), 80, 24).unwrap_err();
        let with_profile = client.spawn_launch(protocol::PROGRAM_GENTLE_SHELL, "C:\\w", None, None, &chosen(None, Some("solo-gemini")), 80, 24).unwrap_err();
        client.close();
        let _ = server.join();
        for err in [plain, with_model, with_profile] {
            assert_eq!(err.code, "host_outdated", "{err:?}");
            assert!(err.message.contains(&format!("protocolo v{old_ver}, esperado v{PROTOCOL_VERSION}")), "{}", err.message);
            assert!(err.message.contains("1 terminal activa"), "{}", err.message);
        }
        let seen = ops.lock().unwrap().clone();
        assert!(!seen.iter().any(|op| ["spawn", "spawn_launch", "shutdown", "kill"].contains(&op.as_str())), "{seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_busy_host_of_a_protocol_this_client_does_not_speak_is_refused_with_a_warning_and_not_killed() {
        let dir = std::env::temp_dir().join(format!("radar-term-newer-busy-{}", uuid::Uuid::new_v4()));
        let newer = PROTOCOL_VERSION + 1;
        let (ops, server) = spawn_mock_host(&dir, newer, newer, one_live_terminal(), None, false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let err = client.list().unwrap_err();
        client.close();
        let _ = server.join();
        assert_eq!(err.code, "host_outdated", "must refuse a host it cannot talk to, got: {err:?}");
        assert!(err.message.contains("1 terminal activa"), "must warn about active terminals: {}", err.message);
        let seen = ops.lock().unwrap().clone();
        assert!(!seen.iter().any(|op| op == "shutdown" || op == "kill"), "must never kill or shut down active terminals: {seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_host_without_active_terminals_is_shut_down_cleanly_instead_of_reused() {
        let dir = std::env::temp_dir().join(format!("radar-term-old-idle-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION.saturating_sub(1);
        let (ops, server) = spawn_mock_host(&dir, old_ver, old_ver, json!([]), None, true);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let err = client.list().unwrap_err();
        client.close();
        let _ = server.join();
        assert_eq!(err.code, "unavailable", "after clean shutdown, client tries to launch new host: {err:?}");
        let seen = ops.lock().unwrap().clone();
        assert!(seen.iter().any(|op| op == "shutdown"), "idle old host must be asked to shut down cleanly: {seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_host_that_becomes_busy_on_shutdown_is_joined_without_hanging_and_starts_nothing() {
        let dir = std::env::temp_dir().join(format!("radar-term-old-race-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION - 1;
        let (ops, server) = spawn_mock_host(&dir, old_ver, old_ver, json!([]), refuses_to_exit(), false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let start = Instant::now();
        assert!(client.list().unwrap().is_empty());
        assert!(start.elapsed() < Duration::from_secs(3), "must not spin until CONNECT_DEADLINE");
        assert!(ops.lock().unwrap().iter().any(|op| op == "shutdown"), "an old host with no terminal is asked to exit");
        let err = client.spawn("claude", "C:\\w", None, 80, 24).unwrap_err();
        client.close();
        let _ = server.join();
        assert_eq!(err.code, "host_outdated", "a start in the old host is refused: {err:?}");
        assert!(!ops.lock().unwrap().iter().any(|op| op == "spawn"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_view_joins_an_old_host_without_shutting_it_down() {
        let dir = std::env::temp_dir().join(format!("radar-term-old-view-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION - 1;
        let (ops, server) = spawn_mock_host(&dir, old_ver, old_ver, json!([]), None, false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let view = TerminalClient::existing(cfg, Arc::new(|_| {}));
        assert!(view.list().unwrap().is_empty());
        let err = view.spawn("claude", "C:\\w", None, 80, 24).unwrap_err();
        view.close();
        let _ = server.join();
        assert_eq!(err.code, "host_outdated", "a view starts nothing in an old host: {err:?}");
        let seen = ops.lock().unwrap().clone();
        assert!(!seen.iter().any(|op| op == "shutdown" || op == "spawn"), "existing view must never shut down host: {seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_json_matching_but_hello_reporting_older_version_is_joined_as_the_older_host_it_is() {
        let dir = std::env::temp_dir().join(format!("radar-term-hello-mismatch-{}", uuid::Uuid::new_v4()));
        let old_ver = PROTOCOL_VERSION - 1;
        let (ops, server) = spawn_mock_host(&dir, PROTOCOL_VERSION, old_ver, one_live_terminal(), refuses_to_exit(), false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        assert_eq!(client.list().unwrap().len(), 1);
        let err = client.spawn("claude", "C:\\w", None, 80, 24).unwrap_err();
        client.close();
        let _ = server.join();
        assert_eq!(err.code, "host_outdated");
        assert!(err.message.contains(&format!("v{old_ver}")), "{}", err.message);
        assert!(!ops.lock().unwrap().iter().any(|op| op == "shutdown" || op == "kill" || op == "spawn"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn matching_protocol_version_connects_and_lists_sessions() {
        let dir = std::env::temp_dir().join(format!("radar-term-match-{}", uuid::Uuid::new_v4()));
        let active = json!([{
            "id": "s1", "program": "claude", "title": "t", "cwd": "C:\\", "linkedSessionId": null,
            "startedMs": 5, "alive": true, "exitCode": null
        }]);
        let (_ops, server) = spawn_mock_host(&dir, PROTOCOL_VERSION, PROTOCOL_VERSION, active, None, false);
        let cfg = ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = TerminalClient::new(cfg, Arc::new(|_| {}));
        let sessions = client.list().unwrap();
        client.close();
        let _ = server.join();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "s1");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
