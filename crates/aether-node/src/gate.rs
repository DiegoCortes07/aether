//! Controller-bound SSH envelope for the two account-scoped service roles.
use super::{lower_hex, state_id};
use super::budget::Origin;
use serde::{Deserialize, Deserializer};
use std::collections::HashSet;
use std::io::{self, Read, Write};

#[cfg(test)]
mod tests;

const SSH_COMMAND: &str = "/usr/local/bin/aether-node serve";
const CLIENT_FLAG: &str = "--client";
const ROLE_FLAG: &str = "--role";
const GATE_VERSION: u8 = 2;
const MAX_CLOCK_SKEW_MS: u64 = 120_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Role { Build, Agent }

#[derive(Debug)]
struct Command { registry: String, role: Role }

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Envelope {
    pub(super) gate: u8,
    pub(super) registry: String,
    pub(super) rid: u64,
    pub(super) request: String,
    pub(super) sent_ms: u64,
    #[serde(default)]
    pub(super) state_id: Option<String>,
}

#[derive(Debug)]
struct Header { v: u8, rid: u64, op: String }

impl<'de> Deserialize<'de> for Header {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, IgnoredAny, MapAccess, Visitor};
        struct HeaderVisitor;
        impl<'de> Visitor<'de> for HeaderVisitor {
            type Value = Header;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object with unique v, rid and op fields")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Header, M::Error> {
                let mut seen = HashSet::new();
                let (mut v, mut rid, mut op) = (None, None, None);
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) { return Err(M::Error::custom("duplicate request field")); }
                    match key.as_str() {
                        "v" => v = Some(map.next_value::<u8>()?),
                        "rid" => rid = Some(map.next_value::<u64>()?),
                        "op" => op = Some(map.next_value::<String>()?),
                        _ => { map.next_value::<IgnoredAny>()?; }
                    }
                }
                Ok(Header {
                    v: v.ok_or_else(|| M::Error::missing_field("v"))?,
                    rid: rid.ok_or_else(|| M::Error::missing_field("rid"))?,
                    op: op.ok_or_else(|| M::Error::missing_field("op"))?,
                })
            }
        }
        deserializer.deserialize_map(HeaderVisitor)
    }
}

fn parse_command(args: &[String]) -> Option<Command> {
    let [gate, client_flag, registry, role_flag, role] = args else { return None };
    if gate != "gate" || client_flag != CLIENT_FLAG || role_flag != ROLE_FLAG || !lower_hex(registry, 64) { return None; }
    let role = match role.as_str() { "build" => Role::Build, "agent" => Role::Agent, _ => return None };
    Some(Command { registry: registry.clone(), role })
}

pub(super) fn legacy_serve_allowed(original: bool, connection: bool) -> bool {
    !original && !connection
}

pub(super) fn local_only() -> bool {
    legacy_serve_allowed(
        std::env::var_os("SSH_ORIGINAL_COMMAND").is_some(),
        std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_CLIENT").is_some(),
    )
}

fn new_work(op: &str) -> bool {
    !matches!(op, "status" | "cancel" | "recv" | "agent_status" | "agent_cancel" |
        "agent_result" | "agent_recv" | "agent_snapshot" | "agent_snapshot_recv" | "agent_events" | "agent_suspend" |
        "agent_checkpoint" | "agent_checkpoint_recv" | "agent_answer" | "agent_steps" | "agent_visit" |
        "agent_auth_poll" | "agent_auth_cancel" | "log")
}

fn capture_build_origin(role: Role, op: &str, sent_ms: u64) -> Result<Option<Origin>, String> {
    if role == Role::Build && op == "start" {
        Origin::capture(Some(sent_ms)).map(Some)
    } else {
        Ok(None)
    }
}

fn clock_ok(op: &str, sent_ms: u64, now_ms: Option<u64>) -> Result<(), &'static str> {
    if sent_ms == 0 { return Err("clock_doubtful"); }
    if let Some(now) = now_ms {
        if new_work(op) && now.abs_diff(sent_ms) > MAX_CLOCK_SKEW_MS { return Err("clock_doubtful"); }
        Ok(())
    } else if new_work(op) { Err("clock_doubtful") } else { Ok(()) }
}

/// Authorizes state continuity after the controller registry check. Only an
/// unbound hello may create a missing ID; every other operation fails closed.
pub(super) fn authorize_state(
    root: &std::path::Path, op: &str, sent_ms: u64, supplied: Option<&str>, now_ms: Option<u64>,
) -> Result<String, &'static str> {
    clock_ok(op, sent_ms, now_ms)?;
    let create = op == "hello" && supplied.is_none();
    let current = state_id(root, create).map_err(|_| "state_changed")?;
    if let Some(id) = supplied {
        if !lower_hex(id, 64) || id != current { return Err("state_changed"); }
    } else if op != "hello" {
        return Err("state_changed");
    }
    Ok(current)
}

/// Validates SSH binding, a v2 envelope and its state/clock proof before the
/// callback can load role policy or dispatch the original v1 request bytes.
fn cli_with<R, W, F>(args: &[String], original_command: Option<&str>, input: R, mut output: W, mut dispatch: F) -> i32
where
    R: Read,
    W: Write,
    F: FnMut(Role, &Envelope, &str, &[u8], &mut W) -> i32,
{
    let Some(command) = parse_command(args) else { return 2; };
    if original_command != Some(SSH_COMMAND) { return 2; }

    let mut bytes = Vec::new();
    let read = input.take((super::MAX_REQUEST_BYTES + 1) as u64).read_to_end(&mut bytes);
    if !matches!(read, Ok(n) if n > 0 && n <= super::MAX_REQUEST_BYTES) { return 2; }
    if bytes.iter().copied().find(|byte| !byte.is_ascii_whitespace()) != Some(b'{') { return 2; }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(&bytes) else { return 2; };
    if envelope.gate != GATE_VERSION || !lower_hex(&envelope.registry, 64) { return 2; }
    let Ok(inner) = serde_json::from_slice::<Header>(envelope.request.as_bytes()) else { return 2; };
    if inner.v != super::VERSION || inner.rid != envelope.rid { return 2; }

    // This remains the first policy-dependent answer, so a different
    // controller learns nothing about the role account or state directory.
    if envelope.registry != command.registry {
        return write_failure(&mut output, envelope.rid, "denied", "other_registry");
    }
    if envelope.sent_ms == 0 || envelope.state_id.as_deref().is_some_and(|id| !lower_hex(id, 64)) { return 2; }
    dispatch(command.role, &envelope, &inner.op, envelope.request.as_bytes(), &mut output)
}

fn write_failure<W: Write>(output: &mut W, rid: u64, code: &str, reason: &str) -> i32 {
    let response = super::failure(rid, code, reason);
    if serde_json::to_writer(&mut *output, &response).is_ok() && output.write_all(b"\n").is_ok() && output.flush().is_ok() { 0 } else { 2 }
}

/// No shell grammar, quoting, alternate whitespace or trailing options.
fn attach<'a>(key: &Command, original: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    if key.role != Role::Agent || original.len() > 320 { return None; }
    let words: Vec<_> = original.split(' ').collect();
    let ["/usr/local/bin/aether-node", "attach", "--client", client, "--state", state,
        "--run", run, "--spec", spec] = words.as_slice() else { return None };
    (*client == key.registry && lower_hex(state, 64) && lower_hex(run, 32) && lower_hex(spec, 64))
        .then_some((*state, *run, *spec))
}

pub(super) fn cli(args: &[String], original_command: Option<&str>, input: impl Read, output: impl Write) -> i32 {
    use std::io::IsTerminal;
    let (stdin, stdout) = (io::stdin().is_terminal(), io::stdout().is_terminal());
    if stdin || stdout {
        let Some(key) = parse_command(args) else { return 2 };
        if !stdin || !stdout { return 2; }
        let Some((state, run, spec)) = original_command.and_then(|line| attach(&key, line)) else { return 2 };
        return super::agent::attach(state, run, spec);
    }
    cli_with(args, original_command, input, output, |role, envelope, op, body, output| match role {
        Role::Build => {
            if serde_json::from_slice::<super::Request>(body).is_err() { return 2; }
            let origin = match capture_build_origin(role, op, envelope.sent_ms) {
                Ok(origin) => origin,
                Err(_) => return write_failure(output, envelope.rid, "denied", "clock_doubtful"),
            };
            let node = super::load_config().and_then(|config| super::state_dir()
                .and_then(|state| super::Node::new(config, state, super::SystemdBackend).map_err(|_| String::from("state unavailable"))));
            match node {
                Ok(mut node) => {
                    let now = super::clock_ms();
                    if let Err(reason) = authorize_state(&node.state_dir, op, envelope.sent_ms, envelope.state_id.as_deref(), now) {
                        return write_failure(output, envelope.rid, "denied", reason);
                    }
                    // Exactly one request is served by this private node instance.
                    node.gated_start_origin = origin;
                    if super::serve_stdio(&node, io::Cursor::new(body), output).is_ok() { 0 } else { 2 }
                }
                Err(_) => 2,
            }
        }
        Role::Agent => super::agent::serve_gated(envelope, op, body, output),
    })
}
