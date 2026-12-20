//! Images the user attached to a chat message, shared with a live agent by path (docs/aether-images.md).
//!
//! `message_agent` types one line of text into an agent's terminal: no bytes go with it. So the images of the turn
//! (already checked by `images::attach`) are written once more as AETHER's own copies, in one folder per mission (or per
//! agent terminal, when the agent is not a mission's), and the message names those copies. The folder lives while the
//! mission or the terminal does: a discard, a stop or a forget removes it (`release`), and any folder whose mission or
//! terminal is gone is removed the next time one is shared (`sweep`).
//!
//! Only checked bytes are written, never the user's file again: what the agent reads is what AETHER validated.

use super::images::ImageInput;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The folder, under the system's temporary directory, that holds every mission's shared images.
const DIR: &str = "aether-shared-images";
const MISSION: &str = "m-";
const TERMINAL: &str = "t-";

/// Where the shared images of every mission live.
pub(crate) fn base() -> PathBuf { std::env::temp_dir().join(DIR) }

/// An id as a folder name: only ASCII letters, digits, `-` and `_`, at most 64 characters.
fn safe(id: &str) -> String {
    id.chars().take(64).map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect()
}

/// The folder of a mission's shared images: it outlives a `/restart` of the mission's terminal.
pub(crate) fn mission_key(id: &str) -> String { format!("{MISSION}{}", safe(id)) }

/// The folder of an agent terminal's shared images, for an agent that is no mission's.
pub(crate) fn terminal_key(hosted_id: &str) -> String { format!("{TERMINAL}{}", safe(hosted_id)) }

/// One image copy an agent can read: its `[Imagen #N]` number in the user's message and its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shared {
    pub number: usize,
    pub path: PathBuf,
}

/// Why nothing was shared.
const NOT_SAVED: &str = "no pude guardar una copia temporal de las imágenes para el agente; no se envió nada";

/// A folder `path` that AETHER may write in: created when missing, never a link.
fn folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|_| NOT_SAVED.to_owned())?;
    let meta = std::fs::symlink_metadata(path).map_err(|_| NOT_SAVED.to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_dir() { return Err(NOT_SAVED.to_owned()); }
    Ok(())
}

/// A new file (never one that was there) with `bytes`, readable only by the user on Unix.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Writes `images` (with their 0-based positions in the user's message) into the folder `key` under `base`, all or
/// none: the copies' paths, in order, or why nothing was shared.
pub(crate) fn share(base: &Path, key: &str, images: &[(usize, ImageInput)]) -> Result<Vec<Shared>, String> {
    folder(base)?;
    let dir = base.join(key);
    folder(&dir)?;
    let mut shared: Vec<Shared> = Vec::with_capacity(images.len());
    for (position, image) in images {
        let number = position + 1;
        let tag = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let path = dir.join(format!("aether-image-{number}-{tag}.{}", image.extension()));
        if write_new(&path, &image.bytes).is_err() {
            let _ = std::fs::remove_file(&path);
            for s in &shared { let _ = std::fs::remove_file(&s.path); }
            return Err(NOT_SAVED.to_owned());
        }
        shared.push(Shared { number, path });
    }
    Ok(shared)
}

/// Whether `key` is a folder name `mission_key` or `terminal_key` can make: a prefix and at most 64 safe characters.
fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 2 + 64 && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Whether `base` is a real folder: a link or a junction (or a missing path) is not, and is never read through.
fn real_dir(base: &Path) -> bool {
    std::fs::symlink_metadata(base).map(|m| m.is_dir() && !m.file_type().is_symlink()).unwrap_or(false)
}

/// Removes the folder `key` under `base` and every copy in it; nothing when there is none. A link is never followed.
pub(crate) fn release(base: &Path, key: &str) {
    if !valid_key(key) || !real_dir(base) { return; }
    let dir = base.join(key);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => { let _ = std::fs::remove_dir_all(&dir); }
        _ => {}
    }
}

/// Removes every mission's or terminal's folder under `base` that `live` says is gone.
pub(crate) fn sweep(base: &Path, live: &dyn Fn(&str) -> bool) {
    if !real_dir(base) { return; }
    let Ok(entries) = std::fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        if !(name.starts_with(MISSION) || name.starts_with(TERMINAL)) || live(&name) { continue; }
        release(base, &name);
    }
}

/// The message an agent receives: the words, then one `[Imagen #N] <path>` per shared copy. One line, as every
/// message typed into an agent is (`actions::clean_message`).
pub(crate) fn forwarded_text(text: &str, shared: &[Shared]) -> String {
    if shared.is_empty() { return text.to_owned(); }
    let list = shared.iter().map(|s| format!("[Imagen #{}] {}", s.number, s.path.display())).collect::<Vec<_>>().join("; ");
    format!("{text} (Imágenes adjuntas por el usuario; ábrelas desde estas rutas, copias temporales de AETHER que existen mientras dure la misión: {list})")
}

/// Markdown section body for a mission handoff (`## attached_images`), mapping each `[Imagen #N]` to its temporary copy.
pub(crate) fn handoff_section(shared: &[Shared]) -> String {
    let lines = shared.iter()
        .map(|s| format!("- [Imagen #{}]: {}", s.number, s.path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Imágenes adjuntas por el usuario en el chat (copias temporales de AETHER que existen mientras dure la misión; ábrelas desde estas rutas):\n\n{lines}"
    )
}

/// What the confirmation card lists: one line per shared copy.
pub(crate) fn card_lines(shared: &[Shared]) -> String {
    shared.iter().map(|s| format!("[Imagen #{}] {}", s.number, s.path.display())).collect::<Vec<_>>().join("\n")
}

/// What a `start_agent` confirmation card lists before the terminal has an id (`t-<id>` copies are created on spawn).
pub(crate) fn pending_card_lines(images: &[(usize, ImageInput)]) -> String {
    images.iter()
        .map(|(position, image)| format!("[Imagen #{}] copia temporal (.{}; se creará al iniciar el agente)", position + 1, image.extension()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `text` explicitly references attached chat images (by `[Imagen #N]` / `[Image #N]` or image words),
/// so a follow-up turn can forward the chat's latest images from history without attaching them to unrelated requests.
pub(crate) fn text_references_images(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("[imagen #") || lower.contains("[image #") {
        return true;
    }
    lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).any(|w| {
        matches!(w,
            "imagen" | "imágenes" | "imagenes" | "captura" | "capturas"
            | "pantallazo" | "pantallazos" | "screenshot" | "screenshots"
            | "foto" | "fotos" | "adjunta" | "adjuntas" | "adjunté" | "adjunte"
            | "adjuntada" | "adjuntadas" | "image" | "images" | "attached"
        )
    })
}

#[cfg(test)]
#[path = "shared_images_tests.rs"]
mod tests;
