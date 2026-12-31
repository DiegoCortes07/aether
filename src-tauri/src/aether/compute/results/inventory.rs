//! Read-only view of one locally retained agent result.
use super::*;
use std::{fs, io::ErrorKind};

const INVENTORY_UNKNOWN: &str = "el resultado retenido no pudo validarse; no se muestra como completo";

/// Summarize only already-retained local result bytes. This never contacts the
/// node, creates a directory, examines a checkout, or invokes Git.
pub(super) fn inspect(db: &Store, r: &Record, kind: Kind) -> Result<String, String> {
    let target = kind.target(db, r)?;
    let Some(dir) = result_dir(db, r.id(), kind)? else {
        return Ok(no_offer(r.id(), kind));
    };
    let offer_path = dir.join("offer.json");
    if private::length(&offer_path)?.is_none() { return Ok(no_offer(r.id(), kind)); }
    let b = offer(&offer_path, r, &target.wire_sha, false, || unreachable!())?;
    if b.files == 0 {
        return Ok(format!("Resultado {}: la oferta sellada indica sin cambios; no hay paquete que recoger ni se contactó al equipo.", r.id()));
    }
    let key = kind.key(&b)?;
    let pack = dir.join("result.pack");
    if let Some(size) = private::length(&pack)? {
        if size != b.bytes || sha256(&private::read(&pack, b.bytes).map_err(|_| INVENTORY_UNKNOWN)?) != b.sha256 {
            return Ok(format!("Resultado {}: hay un paquete local, pero su tamaño o huella no coincide con la oferta; no está verificado y no se ofrece exportación.", r.id()));
        }
        return Ok(format!(
            "Resultado {}: paquete local completo y SHA-256 verificado ({} bytes, {}). Esto no implica aprobación, integración, validación del código ni disponibilidad actual del equipo. Siguiente paso local: /llevar parche {} {}",
            r.id(), b.bytes, b.sha256, r.id(), key
        ));
    }

    let (valid, count, corrupt) = retained_parts(&dir, b.bytes)?;
    let status = if corrupt {
        "Hay al menos un fragmento local no verificado; no se usa como prueba ni se sobrescribe. Revisa la copia antes de continuar."
            .to_owned()
    } else if count == 0 {
        format!("Aún no hay bloques locales de los {} bytes ofrecidos.", b.bytes)
    } else {
        format!("Recogida parcial: {count}/{} bloques locales con huella coincidente, {valid}/{} bytes. Aún no existe un paquete completo revalidado.",
            block_count(b.bytes), b.bytes)
    };
    let next = if corrupt { String::new() } else {
        format!(" Siguiente paso remoto: /llevar recoger {} {key}", r.id())
    };
    Ok(format!(
        "Resultado {}: oferta sellada y ligada al intento confirmado. {status}{next} La huella de fragmentos parciales no certifica el paquete final; no se contactó al equipo.",
        r.id()
    ))
}

fn no_offer(id: &str, kind: Kind) -> String {
    let verb = match kind { Kind::Completed | Kind::Snapshot => "resultado", Kind::Checkpoint => "parcial" };
    format!("Resultado {id}: no hay una oferta local retenida. No se contactó al equipo. Siguiente paso remoto: /llevar {verb} {id}")
}

pub(super) fn result_dir(db: &Store, id: &str, kind: Kind) -> Result<Option<std::path::PathBuf>, String> {
    if !private::safe_dir(&db.dir) { return Err(private::UNSAFE.into()); }
    let results = db.dir.join(kind.folder());
    if !directory_exists_or_absent(&results)? { return Ok(None); }
    let dir = results.join(id);
    if !directory_exists_or_absent(&dir)? { return Ok(None); }
    Ok(Some(dir))
}

/// `symlink_metadata` only: never follow a link in the retained-result path.
fn directory_exists_or_absent(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Ok(meta) if meta.is_dir() && private::safe_dir(path) => Ok(true),
        _ => Err(private::UNSAFE.into()),
    }
}

fn block_count(total: u64) -> u64 {
    total.div_ceil(CHUNK_BYTES as u64)
}

/// Retained part names and contents are bounded by the sealed bundle size.
/// A valid part is only locally consistent data, never proof of a full pack.
fn retained_parts(dir: &Path, total: u64) -> Result<(u64, u64, bool), String> {
    let mut bytes = 0u64;
    let mut blocks = 0u64;
    let mut corrupt = false;
    for index in 0..block_count(total) {
        let offset = index.saturating_mul(CHUNK_BYTES as u64);
        let size = (total - offset).min(CHUNK_BYTES as u64);
        let path = dir.join(format!("{offset}.part"));
        if private::length(&path)?.is_none() { continue; }
        if retained_part(&path, size as usize).is_ok() {
            bytes = bytes.saturating_add(size);
            blocks += 1;
        } else {
            corrupt = true;
        }
    }
    Ok((bytes, blocks, corrupt))
}
