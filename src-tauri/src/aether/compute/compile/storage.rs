use super::{node, transfers, Phase, Record, Store};
use crate::aether::compute::{controller, machines, remote::{self, Target, Transport}};
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

const INVALID: &str = "La ejecución no tiene una identidad Linux terminal confirmada.";
const UNKNOWN: &str = "No se pudo validar el inventario remoto. No se modificó ni se inició nada.";

pub(super) fn available(record: &Record, target: &Target) -> bool {
    record.phase == Phase::Ended && record.outcome.is_some() && record.account.is_some()
        && record.receipt.as_ref().is_some_and(|receipt| {
            receipt["state"] == "ended" && receipt["platform"] == "linux-x64"
                && receipt["run"] == record.id() && receipt["attempt"] == 1
                && receipt["epoch"] == record.plan.run.epoch && receipt["spec_sha"] == target.wire_sha
                && receipt["recipe"] == record.plan.run.recipe.name
        })
}

fn binding(db: &Store, old: &Record, key: &str, now: u64) -> Result<(Target, machines::Machine), String> {
    let record = db.lookup(&old.plan.run.project, old.id())?;
    let target = node::target(&record)?;
    if !available(&record, &target) || record.revision != old.revision
        || record.digest != old.digest || record.challenge() != key {
        return Err(INVALID.into());
    }
    let account = aether_run::sha256(remote::encode(&target)?.as_bytes());
    if record.account.as_deref() != Some(account.as_str()) {
        return Err(INVALID.into());
    }
    let machine = target.current(&db.conn, &record.plan.run).map_err(|_| INVALID)?;
    if machine.user.is_empty() || now < record.changed_ms { return Err(INVALID.into()); }
    Ok((target, machine))
}

/// One question about an attempt that ended. The answer is worth nothing if its permission changed meanwhile.
fn ask(
    db: &Store, record: &Record, key: &str, op: &str, now: u64, transport: &Transport<'_>,
) -> Result<(Value, Target), String> {
    db.writable()?; // A rejected host key must be able to block the registered machine.
    let (target, machine) = binding(db, record, key, now)?;
    let body = json!({
        "op":op, "v":1, "rid":record.revision, "run":record.id(),
        "attempt":1, "epoch":record.plan.run.epoch, "spec_sha":target.wire_sha
    });
    let reply = match transport(&db.dir, &machine, &body) {
        Ok(value) if value["rid"] == record.revision => value,
        Err(error) if error.starts_with("host_key_rejected:") => {
            machines::block_pin(&db.conn, &machine.id, machine.revision, now)?;
            return Err("SSH rechazó la clave del servidor. Equipo bloqueado; revisa /equipos.".into());
        }
        _ => return Err(UNKNOWN.into()),
    };
    if let Some((_, reason)) = controller::denial(&reply) { return Err(reason.into()); }
    // A pause, revocation, pin change, or concurrent record update invalidates this sample.
    let (current, latest) = binding(db, record, key, now)?;
    if current != target || latest.revision != machine.revision { return Err(INVALID.into()); }
    Ok((reply, target))
}

pub(super) fn inspect(
    db: &Store, record: &Record, key: &str, now: u64, transport: &Transport<'_>,
) -> Result<String, String> {
    let (reply, target) = ask(db, record, key, "storage", now, transport)?;
    render(&validate(&reply, record.revision, record, &target)?)
}

/// The end of what a build printed. It is text of the project and of its tools: it explains a failure, proves nothing.
pub(in crate::aether::compute) fn log(
    db: &Store, record: &Record, now: u64, transport: &Transport<'_>,
) -> Result<String, String> {
    let (reply, target) = ask(db, record, record.challenge(), "log", now, transport)?;
    let result = &reply["result"];
    if reply["ok"] != true || result.as_object().is_none_or(|object| object.len() != 6)
        || result["run"] != record.id() || result["attempt"] != 1 || result["epoch"] != record.plan.run.epoch
        || result["spec_sha"] != target.wire_sha || !result["cut"].is_boolean() {
        return Err("La máquina no pudo dar el registro de este trabajo.".into());
    }
    result["text"].as_str().map(str::to_owned).ok_or_else(|| UNKNOWN.into())
}

fn validate(reply: &Value, rid: u64, record: &Record, target: &Target) -> Result<Value, String> {
    let result = &reply["result"];
    if reply.as_object().is_none_or(|object| object.len() != 3)
        || reply["rid"].as_u64() != Some(rid) || reply["ok"] != true
        || result.as_object().is_none_or(|object| object.len() != 10)
        || result["run"] != record.id() || result["attempt"] != 1
        || result["epoch"] != record.plan.run.epoch || result["spec_sha"] != target.wire_sha
        || result["machine"] != target.machine || result["recipe"] != record.plan.run.recipe.name
        || !matches!(result["disk_floor"].as_str(), Some("met" | "not_confirmed"))
        || !matches!(result["checkout"].as_str(), Some("present" | "absent" | "unknown"))
        || result.get("release_files").is_none() || result.get("log_bytes").is_none()
        || !(result["log_bytes"].is_null() || result["log_bytes"].as_u64().is_some()) {
        return Err(UNKNOWN.into());
    }
    let files = &result["release_files"];
    if let Some(names) = crate::aether::compute::auto::delivery::expected_role_files(record) {
        if files["state"] == "unknown" && files.as_object().is_some_and(|object| object.len() == 1) {
            return Ok(result.clone());
        }
        if files["state"] != "observed" || files.as_object().is_none_or(|object| object.len() != 2) {
            return Err(UNKNOWN.into());
        }
        let entries = files.get("files").and_then(Value::as_object).ok_or(UNKNOWN)?;
        if entries.len() != names.len() { return Err(UNKNOWN.into()); }
        for &name in names {
            let item = entries.get(name).and_then(Value::as_object).ok_or(UNKNOWN)?;
            let bytes = item.get("bytes").and_then(Value::as_u64).ok_or(UNKNOWN)?;
            if item.len() != 3 || bytes == 0
                || item.get("digest_recorded").and_then(Value::as_bool) != Some(bytes <= transfers::MAX_FILE)
                || !matches!(item.get("copy").and_then(Value::as_str), Some("retained_unverified" | "not_retained" | "unknown")) {
                return Err(UNKNOWN.into());
            }
        }
    } else if !files.is_null() {
        return Err(UNKNOWN.into());
    }
    Ok(result.clone())
}

fn render(result: &Value) -> Result<String, String> {
    let floor = match result["disk_floor"].as_str() {
        Some("met") => "umbral de espacio libre confirmado",
        Some("not_confirmed") => "umbral de espacio libre no confirmado",
        _ => return Err(UNKNOWN.into()),
    };
    let checkout = match result["checkout"].as_str() {
        Some("present") => "presente",
        Some("absent") => "ausente",
        Some(_) => "desconocido",
        None => return Err(UNKNOWN.into()),
    };
    let log = result["log_bytes"].as_u64().map_or_else(|| "tamaño desconocido".into(), |bytes| format!("{bytes} bytes"));
    let host = result["machine"].as_str().ok_or(UNKNOWN)?;
    let mut output = format!("Almacenamiento en {host} · {floor} (40 GiB)\nCopia de trabajo: {checkout}. Registro de salida: {log}.\nEsta consulta no verifica el contenido ni autoriza borrar archivos.");
    if let Some(files) = result["release_files"]["files"].as_object() {
        output.push_str("\nArtefactos release (tamaños registrados; copia no revalidada):");
        let names: &[&str] = if files.len() == crate::aether::compute::auto::delivery::ALL_FILES.len() {
            &crate::aether::compute::auto::delivery::ALL_FILES
        } else if files.contains_key(transfers::WINDOWS_FILES[0]) {
            &transfers::WINDOWS_FILES
        } else {
            &transfers::FILES
        };
        for &name in names {
            let item = files.get(name).ok_or(UNKNOWN)?;
            let bytes = item["bytes"].as_u64().ok_or(UNKNOWN)?;
            let state = match item["copy"].as_str() {
                Some("retained_unverified") => "copia privada presente, no revalidada",
                Some("not_retained") => "copia no retenida",
                _ => "estado desconocido",
            };
            output.push_str(&format!("\n- {name}: {bytes} bytes; {state}"));
            if bytes > transfers::MAX_FILE {
                output.push_str(". Supera 128 MiB: sin huella; podría quedar solo en la copia de trabajo");
            }
        }
    }
    if result["release_files"]["state"] == "unknown" {
        output.push_str("\nInventario de binarios release: desconocido (manifiesto no disponible o no verificable).");
    }
    Ok(output)
}
