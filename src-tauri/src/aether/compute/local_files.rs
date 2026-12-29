//! Read-only, restart-safe inspection of retained Compute outputs.

use std::{
    fs,
    path::Path,
};

use super::{
    auto::delivery,
    evidence::{CheckStatus, Platform},
    github::{self, Report},
    node, private,
    transfers::{self, ArtifactPlatform, Copy as SavedCopy, MAX_FILE},
    store::{Record, Store},
};

const INVALID: &str = "no se puede comprobar el registro local de archivos";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileState {
    Match,
    Missing,
    Modified,
    Unsafe,
    Extra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SmokeState {
    Runtime,
    Static,
    Failed,
    NotRun,
}

pub(super) fn summary(db: &Store, project: &str, id: &str) -> Result<String, String> {
    let record = db.lookup(project, id)?;
    let short_id = record.id().get(..12).ok_or(INVALID)?;
    let mut lines = vec![
        format!("Archivos retenidos · {short_id} · solo lectura, sin ejecutar en este PC"),
        "Metadatos locales e históricos; sin consulta en vivo.".into(),
    ];
    if record.plan.run.destination != github::DESTINATION {
        node::target(&record)?;
        lines.extend(transported_build(db, &record)?);
        return Ok(lines.join("\n"));
    }
    lines.push("Retención solicitada por Actions: 14 días, no garantizada.".into());
    github::source(&record)?;
    let report = Report::read(&record)?;
    let mut complete_terminal_copies = [false; 2];
    for (index, platform) in [Platform::WindowsX64, Platform::LinuxX64].into_iter().enumerate() {
        let Some(part) = report.as_ref().and_then(|r| r.parts.iter().find(|p| p.platform == platform)) else {
            lines.push(format!("{}: sin recibo local; archivo Actions: estado desconocido.", platform.id()));
            continue;
        };
        let retained = match &part.artifact {
            Some(artifact) if artifact.id > 0 && artifact.bytes > 0
                && artifact.digest.strip_prefix("sha256:").is_some_and(valid_sha) => {
                let sha = artifact.digest.strip_prefix("sha256:").ok_or(INVALID)?;
                let status = if artifact.expired {
                    "caducado según el último registro"
                } else {
                    "no marcado como caducado en el último registro"
                };
                lines.push(format!("{} · archivo Actions: id {} · {} bytes · SHA-256 {}… · {status}.",
                    platform.id(), artifact.id, artifact.bytes, &sha[..12]));
                !artifact.expired
            }
            _ => {
                lines.push(format!("{} · archivo Actions: estado desconocido.", platform.id()));
                false
            }
        };
        let late = github::copies::latest(db, &record, part)?;
        if late.is_some() {
            lines.push(format!("{} · última copia posterior al cierre; no cambia el veredicto.", platform.id()));
        }
        let Some(evidence) = late.as_ref().or(part.evidence.as_ref()) else {
            lines.push(format!("{}: sin evidencia retenida.", platform.id()));
            continue;
        };
        let Some(binding) = evidence.destination.as_deref() else {
            lines.push(format!("{}: sin copia local.",platform.id()));
            continue;
        };
        let folder = github::copies::folder(db,&record,platform,binding)?;
        if !private::safe_dir(&db.dir) { return Err(INVALID.into()); }
        if fs::symlink_metadata(&folder).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            lines.push(format!("{}: faltan las copias retenidas.", platform.id()));
            continue;
        }
        if !private::safe_dir(&folder) {
            lines.push(format!("{}: carpeta insegura; no se abrió ningún archivo.", platform.id()));
            continue;
        }
        let outputs = platform.output_names().collect::<Vec<_>>();
        if evidence.outputs.len() > outputs.len()
            || evidence.outputs.iter().any(|file| !outputs.contains(&file.name)
                || evidence.outputs.iter().filter(|other| other.name == file.name).count() != 1) {
            return Err(INVALID.into());
        }
        let states = inspect_directory(&folder, platform, &outputs, &evidence.outputs);
        let good = states.iter().filter(|(_, state, _)| *state == FileState::Match).count();
        let matching_bytes = states.iter().filter(|(_, state, _)| *state == FileState::Match)
            .filter_map(|(name, _, _)| evidence.outputs.iter().find(|file| file.name == *name).map(|file| file.bytes))
            .fold(0u64, u64::saturating_add);
        lines.push(format!("{}: {good}/{} · tamaño local coincidente: {matching_bytes} bytes; esto no certifica integración.",
            platform.id(), outputs.len()));
        if good > 0 && private::safe_dir(&folder)
            && states.iter().all(|(_, state, _)| !matches!(*state, FileState::Extra | FileState::Unsafe))
        {
            lines.push(format!("  carpeta de copias: {}", folder.display()));
        }
        complete_terminal_copies[index] = retained && record.phase == super::store::Phase::Ended
            && late.is_none() && part.evidence.as_ref().is_some_and(|receipt| {
                receipt.all_outputs_present && receipt.missing_outputs.is_empty() && receipt.outputs.len() == 5
                    && good == 5 && states.len() == outputs.len()
            });
        for (name, state, smoke) in states {
            let file = match state {
                FileState::Match => "SHA-256 coincide",
                FileState::Missing => "faltante",
                FileState::Modified => "modificado",
                FileState::Unsafe => "inseguro o ilegible",
                FileState::Extra => "archivo extra detectado; contenido omitido",
            };
            let check = match smoke {
                SmokeState::Runtime => " · smoke de plataforma registrado",
                SmokeState::Static => " · inspección estática solamente",
                SmokeState::Failed => " · comprobación de formato/smoke registrada como fallida",
                SmokeState::NotRun => " · smoke no disponible/no ejecutado",
            };
            lines.push(format!("  {name}: {file}{check}"));
        }
    }
    if complete_terminal_copies.into_iter().all(|complete| complete) {
        lines.push("Los diez binarios coinciden con los recibos originales. Si necesitas liberar espacio, revisa manualmente la retención en GitHub tras respaldar los recibos y registros originales. No se borró nada.".into());
    }
    Ok(lines.join("\n"))
}

fn inspect_directory(folder: &Path, platform: Platform, known: &[String], expected: &[super::evidence::FileEvidence]) -> Vec<(String, FileState, SmokeState)> {
    let expected_by_name = expected.iter().map(|item| (item.name.as_str(), item)).collect::<std::collections::HashMap<_, _>>();
    let mut results = Vec::with_capacity(known.len() + 1);
    for name in known {
        let Some(file) = expected_by_name.get(name.as_str()) else {
            results.push((name.clone(), FileState::Missing, SmokeState::NotRun));
            continue;
        };
        if file.bytes == 0 || file.bytes > MAX_FILE || !valid_sha(&file.sha256) {
            results.push((name.clone(), FileState::Unsafe, SmokeState::NotRun));
            continue;
        }
        let path = folder.join(name);
        let state = recheck_file(&path, file.bytes, &file.sha256);
        let smoke = match (&file.smoke, file.tested_on) {
            (CheckStatus::Passed, Some(tested_on)) if tested_on == platform => SmokeState::Runtime,
            (CheckStatus::FormatOnly, _) => SmokeState::Static,
            (CheckStatus::Failed, _) => SmokeState::Failed,
            _ => SmokeState::NotRun,
        };
        results.push((name.clone(), state, smoke));
    }
    match fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    results.push(("(nombre omitido)".into(), FileState::Unsafe, SmokeState::NotRun));
                    break;
                };
                let name = entry.file_name();
                if !name.to_str().is_some_and(|name| known.iter().any(|known| known.as_str() == name)) {
                    results.push(("(nombre omitido)".into(), FileState::Extra, SmokeState::NotRun));
                    break;
                }
            }
        }
        Err(_) => results.push(("(nombre omitido)".into(), FileState::Unsafe, SmokeState::NotRun)),
    }
    results
}

fn transported_build(db: &Store, record: &Record) -> Result<Vec<String>, String> {
    if record.plan.run.recipe.name == delivery::RECIPE {
        let mut lines = transported_platform(db, record, ArtifactPlatform::Linux)?;
        lines.extend(transported_platform(db, record, ArtifactPlatform::Windows)?);
        return Ok(lines);
    }
    let platform = if record.plan.run.recipe.name == aether_run::windows_release::RECIPE {
        ArtifactPlatform::Windows
    } else {
        ArtifactPlatform::Linux
    };
    transported_platform(db, record, platform)
}

fn transported_platform(db: &Store, record: &Record, artifact_platform: ArtifactPlatform) -> Result<Vec<String>, String> {
    let is_windows = artifact_platform.is_windows();
    let platform = if is_windows { "Windows" } else { "Linux" };
    let names = artifact_platform.files();
    let saved = transfers::saved_platform_copies(db, record, artifact_platform)?;
    let unrecorded = saved.is_none();
    let allowed_recipe = record.plan.run.recipe.name == delivery::RECIPE
        || record.plan.run.recipe.name == if is_windows { aether_run::windows_release::RECIPE } else { "release" };
    if unrecorded && (!allowed_recipe || record.outcome != Some(super::store::Outcome::Passed)) {
        return Ok(vec![format!("{platform}: sin registro local de descarga.")]);
    }
    // The first cut may precede even the first per-file database checkpoint.
    let copies = saved.unwrap_or_else(|| std::array::from_fn(|_| SavedCopy::Partial));
    let dir = transfers::directory_for(db, record, artifact_platform)?;
    let mut cursor = db.dir.clone();
    if !private::safe_dir(&cursor) { return Err(INVALID.into()); }
    for component in dir.strip_prefix(&db.dir).map_err(|_| INVALID)?.components() {
        let std::path::Component::Normal(part) = component else { return Err(INVALID.into()); };
        cursor.push(part);
        if fs::symlink_metadata(&cursor).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            let missing = if unrecorded {
                if is_windows { "Windows: sin registro local de descarga." } else { "Linux: sin registro local de descarga." }
            } else {
                if is_windows { "Windows: faltan las copias retenidas." } else { "Linux: faltan las copias retenidas." }
            };
            return Ok(vec![missing.into()]);
        }
        if !private::safe_dir(&cursor) { return Err(INVALID.into()); }
    }
    let mut lines = vec![format!("Copia {platform} · comparación local con la última descarga, sin ejecutar.")];
    let mut matching = 0;
    for (index, (name, copy)) in names.iter().copied().zip(copies).enumerate() {
        let mut state = match copy {
            SavedCopy::Complete { bytes, sha256 } => recheck_file(&dir.join(name), bytes, &sha256),
            SavedCopy::Partial | SavedCopy::Missing | SavedCopy::TooLarge | SavedCopy::NotVerified | SavedCopy::LowDisk => FileState::Missing,
        };
        if is_windows && state == FileState::Match {
            let bytes = fs::metadata(dir.join(name)).map_err(|_| INVALID)?.len();
            if !transfers::valid_artifact(&dir.join(name), bytes, true)? { state = FileState::Modified; }
        }
        let status = match state {
            FileState::Match => {
                matching += 1;
                "SHA-256 coincide"
            }
            FileState::Missing => "sin copia completada disponible",
            FileState::Modified => "modificado",
            FileState::Unsafe => "inseguro o ilegible",
            FileState::Extra => "archivo extra detectado",
        };
        if state == FileState::Missing {
            match transfers::partial_bytes_for(&dir, record, index, is_windows) {
                Ok(Some((n, total))) => {
                    lines.push(format!("  {name}: {n} de {total} bytes parciales comprobados · falta comprobar el archivo final"));
                    continue;
                }
                Err(_) => {
                    lines.push(format!("  {name}: fragmentos no verificables; consérvalos separados, no se usarán como copia final"));
                    continue;
                }
                Ok(None) => {}
            }
        }
        lines.push(format!("  {name}: {status}"));
    }
    let mut extra = false;
    for entry in fs::read_dir(&dir).map_err(|_| INVALID)? {
        let name = entry.map_err(|_| INVALID)?.file_name();
        let known = name.to_str().is_some_and(|s| names.contains(&s)
            || transfers::is_part(&dir, s)
            || (s == ".receive.lock" && private::length(&dir.join(s)).is_ok_and(|len| len == Some(0))));
        if !known {
            extra = true;
            lines.push("  archivo adicional o bloque parcial detectado; nombre omitido".into());
            break;
        }
    }
    let count = names.len();
    lines.push(format!("Copias que coinciden con la descarga: {matching}/{count}."));
    if matching == count && !extra && private::safe_dir(&dir) {
        lines.push(format!("  carpeta de copias: {}", dir.display()));
    }
    Ok(lines)
}

fn recheck_file(path: &Path, bytes: u64, expected: &str) -> FileState {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => FileState::Missing,
        Err(_) => FileState::Unsafe,
        Ok(metadata) if !metadata.is_file() => FileState::Unsafe,
        Ok(metadata) if metadata.len() != bytes || bytes > MAX_FILE => FileState::Modified,
        Ok(_) => match transfers::hash_file(path, bytes) {
            Ok(hash) if hash == expected => FileState::Match,
            Ok(_) => FileState::Modified,
            Err(_) => FileState::Unsafe,
        },
    }
}

/// Rehashes a complete saved platform without trusting its receipt path alone.
/// The caller must also bind `folder` to the run through `copies::folder`.
pub(super) fn complete_private_copy(
    root: &Path,
    folder: &Path,
    platform: Platform,
    expected: &[super::evidence::FileEvidence],
) -> bool {
    use std::path::Component;
    if !private::safe_dir(root) || !private::safe_dir(folder) { return false; }
    let Ok(relative) = folder.strip_prefix(root) else { return false; };
    let mut components = relative.components();
    if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
        return false;
    }

    let known = platform.output_names().collect::<Vec<_>>();
    if expected.len() != known.len()
        || known.iter().any(|name| expected.iter().filter(|file| &file.name == name).count() != 1)
        || expected.iter().any(|file| file.bytes == 0 || !known.contains(&file.name))
    {
        return false;
    }
    let inspected = inspect_directory(folder, platform, &known, expected);
    inspected.len() == known.len() && inspected.iter().all(|(_, state, _)| *state == FileState::Match)
}

fn valid_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests;
