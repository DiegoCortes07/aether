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

/// What the interactive chat changes only when the user's words name it: what runs by itself, or rules what agents and
/// windows may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guarded { Ci, Aether, Capabilities, AgentRules, Hooks, GitFiles }

impl Guarded {
    /// For the user: what the file is.
    pub(crate) fn what(self) -> &'static str {
        match self {
            Self::Ci => "es de la integración continua del proyecto",
            Self::Aether => "es de lo que AETHER puede ejecutar en el proyecto",
            Self::Capabilities => "decide los permisos de las ventanas de la aplicación",
            Self::AgentRules => "son instrucciones que siguen los agentes",
            Self::Hooks => "es un hook: se ejecuta solo con cada commit",
            Self::GitFiles => "cambia cómo trata Git el proyecto",
        }
    }
}

/// The names of `path`, in lowercase: its folders and its file.
fn names(path: &Path) -> Vec<String> {
    path.components().filter_map(|c| match c { Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()), _ => None }).collect()
}

pub(crate) fn guarded(path: &Path) -> Option<Guarded> {
    let names = names(path);
    let (file, dirs) = names.split_last()?;
    let file = file.as_str();
    let under = |list: &[&str]| dirs.iter().any(|dir| list.contains(&dir.as_str()));
    if under(&[".aether"]) { return Some(Guarded::Aether); }
    if names.windows(2).any(|two| two == ["src-tauri", "capabilities"]) { return Some(Guarded::Capabilities); }
    if matches!(file, ".gitattributes" | ".gitmodules") { return Some(Guarded::GitFiles); }
    if under(&[".husky", ".githooks", ".git-hooks"]) || file.starts_with(".pre-commit-config.") || file.starts_with("lefthook") || file.starts_with(".lefthook") {
        return Some(Guarded::Hooks);
    }
    let rules = ["claude", "agents", "gemini"].iter().any(|name| file.strip_prefix(name).is_some_and(|rest| matches!(rest, ".md" | ".local.md" | ".override.md")));
    if rules || matches!(file, ".cursorrules" | ".windsurfrules" | ".clinerules" | "copilot-instructions.md") || under(&[".cursor", ".claude", ".codex", ".gemini", ".agents", ".windsurf"]) {
        return Some(Guarded::AgentRules);
    }
    (under(&[".github", ".gitlab", ".circleci", ".buildkite", ".woodpecker"]) || matches!(file, "jenkinsfile")
        || [".gitlab-ci.", "azure-pipelines", ".travis.", ".drone.", "bitbucket-pipelines.", "appveyor.", ".appveyor.", "cloudbuild."].iter().any(|start| file.starts_with(start)))
        .then_some(Guarded::Ci)
}

/// What the interactive chat may change and has to name when it says what it did.
pub(crate) fn noted(path: &Path) -> Option<&'static str> {
    let names = names(path);
    let (file, dirs) = names.split_last()?;
    let file = file.as_str();
    let under = |list: &[&str]| dirs.iter().any(|dir| list.contains(&dir.as_str()));
    let ends = |list: &[&str]| list.iter().any(|end| file.ends_with(end));
    if under(&["vendor", "node_modules", "target", "dist", "build"]) { return Some("está en una carpeta que suele generarse sola"); }
    if under(&["migrations", "migration"]) || ends(&[".sql"]) || matches!(file, "schema.prisma" | "schema.rb") { return Some("es de la base de datos"); }
    if ends(&[".lock", "-lock.json", "-lock.yaml", ".lockb"]) || matches!(file, "go.sum" | "npm-shrinkwrap.json") { return Some("fija las versiones de las dependencias"); }
    if matches!(file, "cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "gemfile" | "pipfile" | "composer.json" | "pom.xml") || ends(&[".csproj"])
        || (file.starts_with("requirements") && file.ends_with(".txt")) {
        return Some("es de las dependencias");
    }
    if file.starts_with("dockerfile") || file.starts_with("docker-compose") || file.starts_with("compose.y") || ends(&[".tf"]) { return Some("es de la infraestructura"); }
    (is_escalated_category(path) || matches!(file, "makefile" | "cmakelists.txt" | "gradlew" | "justfile") || ends(&[".gradle", ".gradle.kts"])).then_some("es de la configuración del proyecto")
}

/// Disk-backed §3.1 validation: ensures `rel` exists as a file, does not escape `project` via symlink/junction,
/// and does not resolve to a secret target.
///
/// Note: hardlinks cannot be reliably distinguished from regular files without platform-specific
/// file-index/inode checks and are treated as normal files (known limitation).
pub(crate) fn validate_existing_file_on_disk(project: &Path, rel: &Path) -> Result<PathBuf, Reason> {
    validate_existing_file_with_rel(project, rel).map(|(canon_file, _)| canon_file)
}

/// Where a new file goes, and the folders it needs that are not there yet, the outer one first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewPlace { pub target: PathBuf, pub rel: PathBuf, pub missing: Vec<PathBuf> }

/// Resolve a new in-project file without following an existing leaf or a symlinked parent.
pub(crate) fn validate_new_file_with_rel(project: &Path, rel: &Path) -> Result<(PathBuf, PathBuf), Reason> {
    let place = new_place(project, rel)?;
    if place.missing.is_empty() { Ok((place.target, place.rel)) } else { Err(Reason::Path) }
}

/// The same for a file whose folders may have to be created: whatever does exist on the way is checked alike.
pub(crate) fn new_place(project: &Path, rel: &Path) -> Result<NewPlace, Reason> {
    if let PathGuard::Refuse(reason) = classify_write_path(project, rel) { return Err(reason); }
    if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir)) { return Err(Reason::Path); }
    let canon_project = std::fs::canonicalize(project).map_err(|_| Reason::Path)?;
    let candidate = canon_project.join(rel);
    if std::fs::symlink_metadata(&candidate).is_ok() { return Err(Reason::Path); }
    let (mut ancestor, mut found, mut missing) = (canon_project.clone(), canon_project.clone(), Vec::new());
    if let Some(parent_rel) = rel.parent() {
        for component in parent_rel.components() {
            if let Component::Normal(name) = component {
                ancestor.push(name);
                match std::fs::symlink_metadata(&ancestor) {
                    Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => return Err(Reason::Path),
                    Ok(_) => found.push(name),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(ancestor.strip_prefix(&canon_project).map_err(|_| Reason::Path)?.to_path_buf()),
                    Err(_) => return Err(Reason::Path),
                }
            }
        }
    }
    let canon_found = std::fs::canonicalize(&found).map_err(|_| Reason::Path)?;
    if !canon_found.is_dir() || !canon_found.starts_with(&canon_project) { return Err(Reason::Path); }
    let leaf = candidate.file_name().ok_or(Reason::Path)?;
    let parent = missing.last().map_or(canon_found, |dir: &PathBuf| canon_project.join(dir));
    let target = parent.join(leaf);
    let inside = target.strip_prefix(&canon_project).map_err(|_| Reason::Path)?.to_path_buf();
    if classify_write_path(&canon_project, &inside) != PathGuard::Ok || is_aether_data_path(&target) { return Err(Reason::Secret); }
    Ok(NewPlace { target, rel: inside, missing })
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
