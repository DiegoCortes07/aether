//! Controller-bound SSH envelope for the two account-scoped service roles.
use super::lower_hex;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};

#[cfg(test)]
mod tests;

const SSH_COMMAND: &str = "/usr/local/bin/aether-node serve";
const CLIENT_FLAG: &str = "--client";
const ROLE_FLAG: &str = "--role";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Role { Build, Agent }

#[derive(Debug)]
struct Command { registry: String, role: Role }

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope { gate: u8, registry: String, rid: u64, request: String }

#[derive(Debug, Deserialize)]
struct Header { v: u8, rid: u64, #[serde(flatten)] _rest: BTreeMap<String, serde_json::Value> }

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

/// Validates the SSH binding and one bounded wrapper before invoking a role.
/// The callback is deliberately the only operation allowed to touch policy or
/// serve a protocol request.
fn cli_with<R, W, F>(args: &[String], original_command: Option<&str>, input: R, mut output: W, mut dispatch: F) -> i32
where
    R: Read,
    W: Write,
    F: FnMut(Role, &[u8], &mut W) -> i32,
{
    let Some(command) = parse_command(args) else { return 2; };
    if original_command != Some(SSH_COMMAND) { return 2; }

    let mut bytes = Vec::new();
    let read = input.take((super::MAX_REQUEST_BYTES + 1) as u64).read_to_end(&mut bytes);
    if !matches!(read, Ok(n) if n > 0 && n <= super::MAX_REQUEST_BYTES) { return 2; }
    // A derived struct can also deserialize a positional sequence. Only
    // named JSON objects are part of the SSH framing protocol.
    if bytes.iter().copied().find(|byte| !byte.is_ascii_whitespace()) != Some(b'{') { return 2; }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(&bytes) else { return 2; };
    if envelope.gate != 1 || !lower_hex(&envelope.registry, 64) { return 2; }
    let Ok(inner) = serde_json::from_slice::<Header>(envelope.request.as_bytes()) else { return 2; };
    if inner.v != super::VERSION || inner.rid != envelope.rid { return 2; }

    if envelope.registry != command.registry {
        let response = super::failure(envelope.rid, "denied", "other_registry");
        return if serde_json::to_writer(&mut output, &response).is_ok()
            && output.write_all(b"\n").is_ok() && output.flush().is_ok() { 0 } else { 2 };
    }
    dispatch(command.role, envelope.request.as_bytes(), &mut output)
}

pub(super) fn cli(args: &[String], original_command: Option<&str>, input: impl Read, output: impl Write) -> i32 {
    cli_with(args, original_command, input, output, |role, body, output| match role {
        Role::Build => {
            let input = io::Cursor::new(body);
            let node = super::load_config().and_then(|config| super::state_dir()
                .and_then(|state| super::Node::new(config, state, super::SystemdBackend).map_err(|_| String::from("state unavailable"))));
            match node {
                Ok(node) => if super::serve_stdio(&node, input, output).is_ok() { 0 } else { 2 },
                Err(_) => super::serve_unavailable(input, output),
            }
        }
        Role::Agent => super::agent::cli(&[String::from("agent-serve")], io::Cursor::new(body), output),
    })
}
