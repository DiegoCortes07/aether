//! Approved launch folders: folders outside the working roots where the user already said yes to starting an agent.
//!
//! The first start in such a folder asks, as any start outside the roots does (`start_folder`). When the user accepts
//! that card and the agent starts, the folder is saved (`Memory::aether_add_launch_folder`, audited) and later starts in
//! that same folder count as starts inside a root: a typed `/new` no longer asks, and a model's proposal runs alone only
//! when the user switched automatic starts on. Only the exact folder counts, never one below it, and `checked` runs
//! again on every start, so a saved folder that became protected, too broad, a working root or a link to somewhere else
//! asks again. A folder that never passes `checked` (keys, configuration or agent data, AppData, system folders, network
//! shares, a whole drive, the home folder, a working root or a folder that holds one) is never saved: every start there
//! keeps asking. The roots themselves are not touched here. `/folders` lists the saved ones and `/folders forget
//! <carpeta>` revokes one.
use super::super::{is_network_path, lookups, norm};
use std::path::{Component, Path};

pub(crate) const PROTECTED: &str = "guarda claves, configuración o datos de agentes, o es del sistema";
pub(crate) const NETWORK: &str = "es una carpeta de red";
pub(crate) const AMBIGUOUS: &str = "la ruta no es completa, o lleva «..» o caracteres invisibles";
pub(crate) const UNAVAILABLE: &str = "no existe en este equipo";
pub(crate) const BROAD: &str = "una unidad entera o tu carpeta personal es demasiado amplia";
/// A working root itself, or a folder inside one: the roots keep their own rules, and such a start says nothing of this.
pub(crate) const ROOT: &str = "es una raíz de trabajo";
pub(crate) const INSIDE_ROOT: &str = "ya está dentro de una raíz de trabajo";
pub(crate) const HOLDS_ROOT: &str = "contiene una raíz de trabajo, y un agente ahí vería todos tus proyectos";

/// System folders, by the first part of the path after the drive.
const SYSTEM: &[&str] = &["windows", "program files", "program files (x86)", "programdata", "$recycle.bin", "system volume information", "recovery"];

/// The folder as it is saved and shown (its real path: links resolved, letter case as on disk, no `\\?\` prefix), or
/// why it cannot be saved.
pub(crate) fn rememberable(path: &str, roots: &[String]) -> Result<String, &'static str> {
    checked(path, roots)
}

/// `path` as typed when its real path is one of `saved` (however it is spelled) and it still passes every guard of
/// `rememberable`. A saved entry is compared as it was saved, never resolved again: a saved folder later replaced by a
/// link leads somewhere the user never approved, and counts neither there nor at the link.
pub(crate) fn approved(path: &str, saved: &[String], roots: &[String]) -> Option<String> {
    if saved.is_empty() { return None; }
    let wanted = norm(&checked(path, roots).ok()?);
    saved.iter().any(|s| norm(s) == wanted).then(|| path.trim().to_owned())
}

/// The entry of `saved` that `path` names: the same text, or the same real path when the folder still exists (a
/// revocation must also work for a folder that was deleted or became protected). Saved entries are never resolved.
pub(crate) fn find(path: &str, saved: &[String]) -> Option<String> {
    let typed = norm(path.trim());
    if typed.is_empty() { return None; }
    let real = Path::new(path.trim()).canonicalize().ok().map(|r| norm(&shown(&r)));
    saved.iter().find(|s| { let s = norm(s); s == typed || real.as_ref() == Some(&s) }).cloned()
}

/// A real path as it is saved and shown: without the `\\?\` prefix `canonicalize` adds on Windows.
fn shown(real: &Path) -> String {
    let text = real.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

/// The shown real path, once every guard passed. Denied names are refused before any disk access.
fn checked(path: &str, roots: &[String]) -> Result<String, &'static str> {
    let path = path.trim();
    if is_network_path(path) || remote_drive(path) { return Err(NETWORK); }
    let folder = Path::new(path);
    let hidden = path.chars().any(|c| c.is_control() || super::is_invisible(c));
    if path.is_empty() || hidden || !folder.is_absolute() || folder.components().any(|c| c == Component::ParentDir) { return Err(AMBIGUOUS); }
    if lookups::denied_anywhere(folder) { return Err(PROTECTED); }
    let real = folder.canonicalize().ok().filter(|p| p.is_dir()).ok_or(UNAVAILABLE)?;
    let text = real.to_string_lossy().into_owned();
    if text.starts_with(r"\\?\UNC\") || (text.starts_with(r"\\") && !text.starts_with(r"\\?\")) { return Err(NETWORK); }
    let shown = shown(&real);
    if is_network_path(&shown) || remote_drive(&shown) { return Err(NETWORK); }
    if lookups::denied_anywhere(&real) || system(&real) { return Err(PROTECTED); }
    if lookups::too_broad(&real) { return Err(BROAD); }
    for root in roots.iter().filter_map(|r| Path::new(r).canonicalize().ok()) {
        if root == real { return Err(ROOT); }
        if root.starts_with(&real) { return Err(HOLDS_ROOT); }
        if real.starts_with(&root) { return Err(INSIDE_ROOT); }
    }
    Ok(shown)
}

/// `C:\Windows`, `C:\Program Files` and the like: the first part of the path after the drive.
fn system(real: &Path) -> bool {
    real.components()
        .find_map(|c| match c { Component::Normal(name) => Some(name.to_string_lossy().trim_end_matches(['.', ' ']).to_lowercase()), _ => None })
        .is_some_and(|first| SYSTEM.contains(&first.as_str()))
}

/// A drive letter Windows maps to a network share.
fn remote_drive(path: &str) -> bool {
    #[cfg(windows)]
    {
        let bytes = path.as_bytes();
        if bytes.get(1) == Some(&b':') && bytes[0].is_ascii_alphabetic() { return crate::terminal::sys::is_remote_drive(bytes[0] as char); }
    }
    #[cfg(unix)]
    return crate::terminal::sys::is_remote_path(std::path::Path::new(path));
    #[cfg(windows)]
    {
        let _ = path;
        false
    }
}
