//! Write-path guards (§3.1) and category escalation rules (§3.2).

use super::Reason;
use crate::assistant::lookups::{denied_anywhere, secret_dir, secretish_component, too_broad};
use crate::platform_paths::{is_aether_data_path, is_unix_system_path};
use std::path::{Component, Path, PathBuf, Prefix};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathGuard {
    Ok,
    Refuse(Reason),
}

const WINDOWS_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL",
    "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_windows_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    WINDOWS_DEVICES.contains(&stem.to_ascii_uppercase().as_str())
}

fn is_8_3_short_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit())
}

fn is_unc_str(s: &str) -> bool {
    s.starts_with("\\\\") || s.starts_with("//")
}

fn has_unc_prefix(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c,
            Component::Prefix(p) if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        )
    })
}

fn norm_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(n) => {
                let s = n.to_string_lossy();
                if cfg!(windows) {
                    Some(s.to_lowercase())
                } else {
                    Some(s.into_owned())
                }
            }
            Component::CurDir => None,
            Component::ParentDir => Some("..".to_owned()),
            Component::RootDir => Some("/".to_owned()),
            Component::Prefix(p) => {
                let s = p.as_os_str().to_string_lossy();
                let s = if let Some(rest) = s.strip_prefix("\\\\?\\") {
                    if rest.starts_with("UNC\\") || rest.starts_with("unc\\") {
                        s.as_ref()
                    } else {
                        rest
                    }
                } else {
                    s.as_ref()
                };
                if cfg!(windows) {
                    Some(s.to_lowercase())
                } else {
                    Some(s.to_owned())
                }
            }
        })
        .collect()
}

pub(crate) fn same_rel_path(a: &Path, b: &Path) -> bool {
    norm_components(a) == norm_components(b)
}

/// Strips `project` prefix when `target` is an absolute path inside `project` (case-insensitive on Windows).
pub(crate) fn relative_to_project<'a>(project: &Path, target: &'a Path) -> &'a Path {
    if !target.is_absolute() {
        return target;
    }
    let proj_comps = norm_components(project);
    let tgt_comps = norm_components(target);
    if !proj_comps.is_empty() && tgt_comps.starts_with(&proj_comps) {
        let mut rem = target.components();
        let mut remaining = proj_comps.len();
        while remaining > 0 {
            match rem.next() {
                Some(Component::CurDir) => continue,
                Some(_) => remaining -= 1,
                None => break,
            }
        }
        rem.as_path()
    } else {
        target
    }
}

/// Pure §3.1 write-path guard (no disk IO).
/// Checks `target` relative to an already-allowed `project` (project-level `denied_anywhere` is enforced
/// when authorizing the project root, matching `lookups::resolve` so Windows `AppData/Local/Temp` test
/// fixtures work while any secret dir inside `project` is refused).
pub(crate) fn classify_write_path(project: &Path, target: &Path) -> PathGuard {
    if too_broad(project) || is_unix_system_path(project) || is_aether_data_path(project) {
        return PathGuard::Refuse(Reason::Path);
    }

    let raw = target.to_string_lossy();
    if raw.trim().is_empty() || is_unc_str(&raw) || has_unc_prefix(target) {
        return PathGuard::Refuse(Reason::Path);
    }

    let rel = if target.is_absolute() {
        let stripped = relative_to_project(project, target);
        if stripped == target {
            return PathGuard::Refuse(Reason::Path);
        }
        stripped
    } else {
        target
    };

    if rel.as_os_str().is_empty() {
        return PathGuard::Refuse(Reason::Path);
    }

    let mut has_normal = false;
    let mut parts = rel.components();
    while let Some(comp) = parts.next() {
        match comp {
            Component::Normal(os_name) => {
                has_normal = true;
                let name = os_name.to_string_lossy();
                if name.ends_with('.') || name.ends_with(' ') {
                    return PathGuard::Refuse(Reason::Path);
                }
                if name.contains(':') || is_8_3_short_name(&name) || is_windows_device_name(&name) {
                    return PathGuard::Refuse(Reason::Path);
                }
                if secret_dir(&name) || secretish_component(&name, || parts.as_path().as_os_str().is_empty()) {
                    return PathGuard::Refuse(Reason::Secret);
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return PathGuard::Refuse(Reason::Path);
            }
        }
    }

    if !has_normal {
        return PathGuard::Refuse(Reason::Path);
    }

    if denied_anywhere(rel) || is_aether_data_path(&project.join(rel)) {
        return PathGuard::Refuse(Reason::Secret);
    }

    PathGuard::Ok
}

/// Rejects NUL bytes and non-UTF-8 content per §3.1.
pub(crate) fn is_binary_bytes(bytes: &[u8]) -> bool {
    bytes.contains(&0) || std::str::from_utf8(bytes).is_err()
}

/// Detects generated-file markers in the first 5 lines (§3.2).
pub(crate) fn has_generated_header(text: &str) -> bool {
    text.lines().take(5).any(|line| {
        line.contains("@generated") || line.to_ascii_uppercase().contains("DO NOT EDIT")
    })
}

/// §3.2 category escalations (dependencies, CI/infra/YAML, migrations, build/config, agent instructions,
/// git config, vendor/build directories).
pub(crate) fn is_escalated_category(path: &Path) -> bool {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    if comps.is_empty() {
        return false;
    }

    // Directory-based categories.
    for dir in &comps[..comps.len().saturating_sub(1)] {
        if matches!(
            dir.as_str(),
            ".github"
                // What a project declares as its own verification is what `run_command` runs (`declared`).
                | ".aether"
                | ".cargo"
                | ".cursor"
                | "migrations"
                | "migration"
                | "vendor"
                | "node_modules"
                | "target"
                | "dist"
                | "build"
        ) {
            return true;
        }
    }
    if comps.windows(2).any(|w| w == ["src-tauri", "capabilities"]) {
        return true;
    }

    let file = comps.last().map(String::as_str).unwrap_or("");
    if matches!(
        file,
        "cargo.toml"
            | "cargo.lock"
            | "package.json"
            | "pnpm-lock.yaml"
            | "package-lock.json"
            | "yarn.lock"
            | "pyproject.toml"
            | "go.mod"
            | "go.sum"
            | "schema.prisma"
            | "schema.rb"
            | "build.rs"
            | "tauri.conf.json"
            | "claude.md"
            | "agents.md"
            | "gemini.md"
            | ".cursorrules"
            | ".gitattributes"
            | ".gitmodules"
    ) {
        return true;
    }

    if (file.starts_with("requirements") && file.ends_with(".txt"))
        || file.starts_with("dockerfile")
        || file.starts_with("docker-compose")
        || file.starts_with("rust-toolchain")
    {
        return true;
    }

    if [".csproj", ".sln", ".tf", ".yml", ".yaml", ".sql"]
        .iter()
        .any(|ext| file.ends_with(ext))
    {
        return true;
    }

    if [".config.js", ".config.ts", ".config.mjs", ".config.cjs"]
        .iter()
        .any(|ext| file.ends_with(ext))
    {
        return true;
    }

    false
}

/// Disk-backed §3.1 validation: ensures `rel` exists as a file, does not escape `project` via symlink/junction,
/// and does not resolve to a secret target.
///
/// Note: hardlinks cannot be reliably distinguished from regular files without platform-specific
/// file-index/inode checks and are treated as normal files (known limitation).
pub(crate) fn validate_existing_file_on_disk(project: &Path, rel: &Path) -> Result<PathBuf, Reason> {
    validate_existing_file_with_rel(project, rel).map(|(canon_file, _)| canon_file)
}

/// Resolve a new in-project file without following an existing leaf or a symlinked parent.
pub(crate) fn validate_new_file_with_rel(project: &Path, rel: &Path) -> Result<(PathBuf, PathBuf), Reason> {
    if let PathGuard::Refuse(reason) = classify_write_path(project, rel) { return Err(reason); }
    if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir)) { return Err(Reason::Path); }
    let canon_project = std::fs::canonicalize(project).map_err(|_| Reason::Path)?;
    let candidate = canon_project.join(rel);
    if std::fs::symlink_metadata(&candidate).is_ok() { return Err(Reason::Path); }
    let mut ancestor = canon_project.clone();
    if let Some(parent_rel) = rel.parent() {
        for component in parent_rel.components() {
            if let Component::Normal(name) = component {
                ancestor.push(name);
                let metadata = std::fs::symlink_metadata(&ancestor).map_err(|_| Reason::Path)?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() { return Err(Reason::Path); }
            }
        }
    }
    let parent = candidate.parent().ok_or(Reason::Path)?;
    let canon_parent = std::fs::canonicalize(parent).map_err(|_| Reason::Path)?;
    if !canon_parent.is_dir() || !canon_parent.starts_with(&canon_project) { return Err(Reason::Path); }
    let leaf = candidate.file_name().ok_or(Reason::Path)?;
    let target = canon_parent.join(leaf);
    let inside = target.strip_prefix(&canon_project).map_err(|_| Reason::Path)?.to_path_buf();
    if classify_write_path(&canon_project, &inside) != PathGuard::Ok || is_aether_data_path(&target) { return Err(Reason::Secret); }
    Ok((target, inside))
}

/// Validates an existing file on disk and returns `(canonical_file, canonical_rel_path)`
/// stripped from `canonicalize(project)` so in-project symlinks pointing to escalated files
/// (e.g. `Cargo.toml`, `build.rs`) cannot bypass §3.2.
pub(crate) fn validate_existing_file_with_rel(
    project: &Path,
    rel: &Path,
) -> Result<(PathBuf, PathBuf), Reason> {
    if let PathGuard::Refuse(r) = classify_write_path(project, rel) {
        return Err(r);
    }
    let canon_project = std::fs::canonicalize(project).map_err(|_| Reason::Path)?;
    if too_broad(&canon_project) || is_unix_system_path(&canon_project) || is_aether_data_path(&canon_project) {
        return Err(Reason::Path);
    }

    let rel = relative_to_project(project, rel);
    let candidate = canon_project.join(rel);
    if std::fs::symlink_metadata(&candidate).is_err() {
        return Err(Reason::Path);
    }

    let canon_file = std::fs::canonicalize(&candidate).map_err(|_| Reason::Path)?;
    if !canon_file.is_file() || !canon_file.starts_with(&canon_project) {
        return Err(Reason::Path);
    }

    let inside = canon_file.strip_prefix(&canon_project).map_err(|_| Reason::Path)?;
    if is_aether_data_path(&canon_file) {
        return Err(Reason::Secret);
    }
    if denied_anywhere(inside) {
        return Err(Reason::Secret);
    }
    let mut parts = inside.components();
    while let Some(comp) = parts.next() {
        if let Component::Normal(n) = comp {
            let s = n.to_string_lossy();
            if secret_dir(&s) || secretish_component(&s, || parts.as_path().as_os_str().is_empty()) {
                return Err(Reason::Secret);
            }
        }
    }

    let rel_inside = inside.to_path_buf();
    Ok((canon_file, rel_inside))
}
