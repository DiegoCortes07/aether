//! Explicit export of a previously received, revalidated result as a private patch.
use super::*;

#[cfg(test)]
mod tests;

const PATCH_LIMIT: u64 = MAX_PACK;

/// Revalidates the received pack and writes a binary-safe patch outside the checkout.
/// This operation never applies a patch or changes refs, index, or worktree files.
pub(in crate::aether::compute) fn export_patch(db: &Store, repo: &Checkout<'_>, bundle: &Bundle, pack: &Path) -> Result<String, String> {
    let inspection = super::inspect(db, repo, bundle, pack)?;
    let args = diff_args(&bundle.base, &bundle.commit)?;
    let quarantine = db.dir.join("quarantine").join(&bundle.run);
    let bytes = repo.runner.compute_quarantine_patch(&quarantine, &args)
        .map_err(|_| "no se pudo generar el parche privado del resultado".to_owned())?;
    if bytes.is_empty() || bytes.len() as u64 > PATCH_LIMIT {
        return Err("el parche está vacío o supera el límite seguro".into());
    }

    export_dir(db, &bundle.run)?;
    publish_patch_file(&patch_path(db, &bundle.run), &bytes)?;
    Ok(format!("{inspection}\n{}", summary(&bundle.run, &bytes)))
}

fn diff_args(base: &str, commit: &str) -> Result<Vec<String>, String> {
    if !super::hex(base, 40) || !super::hex(commit, 40) || base == commit {
        return Err(INVALID.into());
    }
    Ok([
        "diff", "--binary", "--full-index", "--no-ext-diff", "--no-textconv", "--no-renames",
        "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/",
    ].into_iter().map(str::to_owned).chain([base.to_owned(), commit.to_owned(), "--".to_owned()]).collect())
}

pub(in crate::aether::compute) fn patch_path(db: &Store, run: &str) -> PathBuf {
    db.dir.join("exports").join(run).join("changes.patch")
}

fn export_dir(db: &Store, run: &str) -> Result<(), String> {
    if !super::hex(run, 32) { return Err(INVALID.into()); }
    super::ensure_private_chain(db, &db.dir.join("exports").join(run))
}

fn publish_patch_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() as u64 > PATCH_LIMIT { return Err(INVALID.into()); }
    match super::super::private::length(path).map_err(|_| INVALID)? {
        Some(_) => {
            if super::super::private::read(path, PATCH_LIMIT).map_err(|_| INVALID)? == bytes {
                return Ok(());
            }
            return Err("ya existe un parche distinto para este resultado".into());
        }
        None => {}
    }
    let published = super::super::private::publish(path, |file| {
        file.write_all(bytes).map_err(|_| INVALID.to_owned())
    });
    match published {
        Ok(()) => Ok(()),
        Err(_) if super::super::private::read(path, PATCH_LIMIT).is_ok_and(|existing| existing == bytes) => Ok(()),
        Err(_) => Err(INVALID.into()),
    }
}

fn summary(run: &str, bytes: &[u8]) -> String {
    format!(
        "Parche privado preparado; no se aplicó ni se integró.\nArchivo: compute/exports/{run}/changes.patch\nSHA-256: {}\nRiesgo: el parche contiene los cambios completos; revísalo antes de cualquier uso.",
        aether_run::sha256(bytes),
    )
}
