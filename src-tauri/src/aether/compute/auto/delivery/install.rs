//! Opt-in safe local installation of verified release binaries.
//! Mirrors `scripts/verify.mjs::freeRunningBinaries` for Windows locked `.exe` files:
//! re-verifies SHA-256 + PE32+ format before touching any destination, stages sibling temp files,
//! rotates live files to `.old-<uuid>` (rolling back atomically on error), cleans stale `.old-*`
//! leftovers, and reports `restart_required: true` whenever a live executable was in use.

use super::{BinaryCopy, LINUX_FILES, WINDOWS_FILES};
use crate::aether::compute::{private, transfers};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct InstallReport {
    pub installed_paths: Vec<PathBuf>,
    pub restart_required: bool,
    pub cleaned_old: usize,
}

/// Maps each allowlisted Aether release binary to its Cargo target release directory.
pub(super) fn target_dir_for(repo_root: &Path, file_name: &str) -> Result<PathBuf, String> {
    if matches!(file_name, "aether-worktrees" | "aether-worktrees.exe") {
        return Ok(repo_root
            .join("crates")
            .join("aether-worktrees")
            .join("target")
            .join("release"));
    }
    if LINUX_FILES.contains(&file_name) || WINDOWS_FILES.contains(&file_name) {
        return Ok(repo_root.join("src-tauri").join("target").join("release"));
    }
    Err(format!("binario no reconocido para instalación local: {file_name}"))
}

pub(super) fn install_release_binaries(
    repo_root: &Path,
    copies: &[BinaryCopy],
    is_windows: bool,
) -> Result<InstallReport, String> {
    if copies.is_empty() {
        return Err("no hay ejecutables verificados para instalar".into());
    }
    let mut plan = Vec::with_capacity(copies.len());
    for copy in copies {
        let dir = target_dir_for(repo_root, &copy.name)?;
        plan.push((copy.clone(), dir));
    }
    install_to_destinations(&plan, is_windows)
}

pub(super) fn install_to_destinations(
    items: &[(BinaryCopy, PathBuf)],
    is_windows: bool,
) -> Result<InstallReport, String> {
    install_to_destinations_with(
        items,
        is_windows,
        &|from, to| fs::rename(from, to),
        &|path| fs::remove_file(path),
    )
}

pub(super) fn install_to_destinations_with(
    items: &[(BinaryCopy, PathBuf)],
    is_windows: bool,
    rename_fn: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
    remove_fn: &dyn Fn(&Path) -> std::io::Result<()>,
) -> Result<InstallReport, String> {
    if items.is_empty() {
        return Err("no hay ejecutables verificados para instalar".into());
    }
    // 1. Pre-verify every source artifact before mutating any destination directory.
    let mut verified_bytes: Vec<(&BinaryCopy, &Path, Vec<u8>)> = Vec::with_capacity(items.len());
    for (copy, dest_dir) in items {
        let expected_names = if is_windows { &WINDOWS_FILES } else { &LINUX_FILES };
        if !expected_names.contains(&copy.name.as_str()) {
            return Err(format!("archivo no admitido para esta plataforma: {}", copy.name));
        }
        let len = private::length(&copy.path)?
            .ok_or_else(|| format!("falta la copia verificada de {}", copy.name))?;
        if len != copy.bytes || len == 0 || len > transfers::MAX_FILE {
            return Err(format!("el tamaño local de {} cambió antes de instalar", copy.name));
        }
        if transfers::hash_file(&copy.path, len)? != copy.sha256 {
            return Err(format!("la huella SHA-256 de {} ya no coincide", copy.name));
        }
        if is_windows && !transfers::valid_artifact(&copy.path, len, true)? {
            return Err(format!("{} no pasó la comprobación de formato PE32+", copy.name));
        }
        let data = private::read(&copy.path, transfers::MAX_FILE)?;
        if data.len() as u64 != copy.bytes {
            return Err(format!("no se pudo leer íntegramente {}", copy.name));
        }
        if dest_dir.exists() && !private::safe_dir(dest_dir) {
            return Err(format!("la carpeta destino {} no es un directorio seguro", dest_dir.display()));
        }
        verified_bytes.push((copy, dest_dir.as_path(), data));
    }

    let mut report = InstallReport::default();
    let mut cleaned_dirs = std::collections::BTreeSet::new();

    for (copy, dest_dir, data) in verified_bytes {
        fs::create_dir_all(dest_dir)
            .map_err(|e| format!("no se pudo crear {}: {e}", dest_dir.display()))?;
        if !private::safe_dir(dest_dir) {
            return Err(format!("la carpeta destino {} no es segura", dest_dir.display()));
        }
        if cleaned_dirs.insert(dest_dir.to_path_buf()) {
            report.cleaned_old += clean_stale_old_files(dest_dir, remove_fn);
        }

        let dest = dest_dir.join(&copy.name);
        if fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink() || !m.is_file()) {
            return Err(format!("el destino {} es un enlace o no es un archivo regular", dest.display()));
        }

        let staged = dest_dir.join(format!(
            ".{}.stage-{}",
            copy.name,
            uuid::Uuid::new_v4().simple()
        ));
        write_staged(&staged, &data)?;
        if transfers::hash_file(&staged, copy.bytes)? != copy.sha256 {
            let _ = fs::remove_file(&staged);
            return Err(format!("falló la verificación tras copiar {}", copy.name));
        }

        let existed = dest.exists();
        if !existed {
            if let Err(err) = rename_fn(&staged, &dest) {
                let _ = fs::remove_file(&staged);
                return Err(format!("no se pudo colocar {}: {err}", dest.display()));
            }
            report.installed_paths.push(dest);
            continue;
        }

        // Rotate existing executable aside first: on Windows a running `.exe` can be renamed
        // even when it cannot be overwritten or unlinked.
        let aside = dest_dir.join(format!("{}.old-{}", copy.name, uuid::Uuid::new_v4()));
        if let Err(err) = rename_fn(&dest, &aside) {
            let _ = fs::remove_file(&staged);
            return Err(format!("no se pudo apartar el ejecutable anterior {}: {err}", dest.display()));
        }
        if let Err(err) = rename_fn(&staged, &dest) {
            // Roll back so a valid executable stays at `dest` at every moment.
            let _ = rename_fn(&aside, &dest);
            let _ = fs::remove_file(&staged);
            return Err(format!("no se pudo reemplazar {} (se restauró el anterior): {err}", dest.display()));
        }
        // If unlinking the rotated `.old-<uuid>` fails, a running process still maps it.
        if remove_fn(&aside).is_err() {
            report.restart_required = true;
        }
        report.installed_paths.push(dest);
    }

    Ok(report)
}

fn write_staged(staged: &Path, data: &[u8]) -> Result<(), String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o755);
    }
    let mut file = opts
        .open(staged)
        .map_err(|e| format!("no se pudo preparar archivo temporal {}: {e}", staged.display()))?;
    file.write_all(data)
        .and_then(|_| file.sync_all())
        .map_err(|e| {
            let _ = fs::remove_file(staged);
            format!("no se pudo escribir archivo temporal {}: {e}", staged.display())
        })?;
    Ok(())
}

fn is_stale_old_name(name: &str) -> bool {
    if let Some((prefix, suffix)) = name.rsplit_once(".old-") {
        !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
            && (WINDOWS_FILES.contains(&prefix) || LINUX_FILES.contains(&prefix))
    } else {
        false
    }
}

fn clean_stale_old_files(
    dir: &Path,
    remove_fn: &dyn Fn(&Path) -> std::io::Result<()>,
) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if is_stale_old_name(name) && remove_fn(&entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}
