use serde_json::Value;

pub(super) const CLOCK_SKEW_MS: u64 = 120_000;
pub(super) const MAX_PROBE_LATENCY_MS: u64 = 30_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether::compute) struct StateEvidence {
    pub state_id: String,
    pub boot_id: String,
    pub now_ms: u64,
}

use super::super::machines::valid_state_id as valid_id;

pub(super) fn parse(result: &Value) -> Result<StateEvidence, String> {
    let state_id = result
        .get("state_id")
        .and_then(Value::as_str)
        .filter(|value| valid_id(value))
        .ok_or("Identidad persistente remota inválida.")?;
    let boot_id = result
        .get("boot_id")
        .and_then(Value::as_str)
        .filter(|value| valid_id(value))
        .ok_or("Identidad de arranque remota inválida.")?;
    let now_ms = result
        .get("now_ms")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or("Reloj remoto inválido.")?;
    Ok(StateEvidence {
        state_id: state_id.to_owned(),
        boot_id: boot_id.to_owned(),
        now_ms,
    })
}

pub(super) fn clock_ok(remote_ms: u64, sent_ms: u64) -> bool {
    remote_ms.abs_diff(sent_ms) <= CLOCK_SKEW_MS
}

pub(super) fn latency_ok(elapsed_ms: u64) -> bool {
    elapsed_ms <= MAX_PROBE_LATENCY_MS
}

#[cfg(test)]
mod tests;
