//! Registry tags prevent an accidental second controller, not authentication.
//! SSH still pins the host and authenticates a dedicated, restricted key.
use super::{machines::{self, Machine}, private};
use rusqlite::Connection;
use std::{io::Write, path::{Path, PathBuf}};

#[cfg(test)]
mod tests;

const FILE: &str = "controller.local";
const KEYS: &str = "compute-ssh-keys";
const UNAVAILABLE: &str = "No se pudo verificar el registro local de Compute. Si restauraste una copia, aísla el PC anterior y vuelve a vincular el equipo con una clave nueva.";
pub(super) const OTHER: &str = "El equipo reconoce otro registro de Compute. No repitas el envío. Revisa el usuario, la clave restringida y /equipos preparar.";

fn root(db: &Connection) -> Result<&Path, String> {
    db.path().map(Path::new).filter(|p| p.is_absolute() && p.file_name().is_some_and(|f| f == "runs.db"))
        .and_then(Path::parent).ok_or_else(|| UNAVAILABLE.into())
}

fn read(root: &Path) -> Result<Vec<u8>, String> {
    if !private::safe_dir(root) { return Err(UNAVAILABLE.into()); }
    let bytes = private::read(&root.join(FILE), 32).map_err(|_| UNAVAILABLE)?;
    if bytes.len() != 32 || !bytes.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)) {
        return Err(UNAVAILABLE.into());
    }
    Ok(bytes)
}

/// Called only when adding a machine, under the registration write transaction.
/// A database backup alone must never silently transfer the controller identity.
pub(super) fn enroll(db: &Connection) -> Result<(), String> {
    // An in-memory registry may model local policies but cannot use SSH.
    if db.path().is_none_or(str::is_empty) { return Ok(()); }
    let dir = root(db)?;
    if !private::safe_dir(dir) { return Err(UNAVAILABLE.into()); }
    let path = dir.join(FILE);
    if private::length(&path)?.is_none() {
        let seed = uuid::Uuid::new_v4().simple().to_string();
        private::publish(&path, |out| out.write_all(seed.as_bytes()).map_err(|_| UNAVAILABLE.into()))?;
    }
    read(dir).map(|_| ())
}

pub(super) fn for_db(db: &Connection, machine: &Machine) -> Result<String, String> {
    for_machine(root(db)?, machine)
}

/// Where the keys made for the installer of a machine are kept.
pub(super) fn keys(root: &Path) -> PathBuf { root.join(KEYS) }

/// The public half of a key of this PC, without its comment.
pub(super) fn public_key(identity: &Path) -> Result<String, String> {
    const MISSING: &str = "Falta la clave SSH de ese equipo o está dañada. Crea otro instalador con /equipos instalador nuevo.";
    let bytes = private::read(&identity.with_extension("pub"), 1024).map_err(|_| MISSING)?;
    let text = String::from_utf8(bytes).map_err(|_| MISSING)?;
    let fields: Vec<_> = text.split_ascii_whitespace().take(2).collect();
    machines::parse_pin(&fields.join(" ")).map(|(key, _)| key).map_err(|_| MISSING.into())
}

/// An installer carries this tag before the machine exists, so it depends on its key and not on the address:
/// Google can give the same machine another IP.
pub(super) fn for_key(root: &Path, identity: &Path) -> Result<String, String> {
    let binding = ("aether-node-gate/3", read(root)?, public_key(identity)?);
    Ok(aether_run::sha256(&serde_json::to_vec(&binding).map_err(|_| UNAVAILABLE)?))
}

pub(super) fn for_machine(root: &Path, machine: &Machine) -> Result<String, String> {
    if let Some(identity) = machine.identity_file.as_deref().map(Path::new).filter(|path| path.starts_with(keys(root))) {
        return for_key(root, identity);
    }
    // Do not reveal a common PC identifier across endpoints. A new registration
    // or pin needs a new forced command; ordinary observations do not.
    let seed = read(root)?;
    let binding = ("aether-node-gate/1", seed, &machine.id, &machine.user, &machine.host,
        machine.port, &machine.fingerprint, machine.created_ms);
    Ok(aether_run::sha256(&serde_json::to_vec(&binding).map_err(|_| UNAVAILABLE)?))
}

pub(super) const STATE: &str = "No coincide o falta la identidad del estado persistente. No repitas el envío ni des por perdido el intento. Comprueba el disco y el usuario del nodo.";
pub(super) const CLOCK: &str = "El reloj del nodo o del PC no es fiable. Comprueba la hora de ambos. No repitas un envío sin confirmar el estado anterior.";

pub(super) fn explanation(reason: &str) -> Option<&'static str> {
    match reason {
        "other_registry" => Some(OTHER),
        "state_changed" => Some(STATE),
        "clock_doubtful" => Some(CLOCK),
        _ => None,
    }
}

pub(super) fn denial(v: &serde_json::Value) -> Option<(&str, &'static str)> {
    if v["ok"] != false || v["error"]["code"] != "denied" { return None; }
    let reason = v["error"]["reason"].as_str()?;
    Some((reason, explanation(reason)?))
}
