//! Saved prompts and the user's own commands (aether-tui-terminal-manager S14 «Plantillas/prompts guardados (`/prompt
//! <nombre>`) y comandos propios del usuario en un archivo»): Markdown files the user keeps in the data root that
//! `/export` already uses (`<raíz>/prompts/<nombre>.md`, `<raíz>/commands/<nombre>.md`). This module only reads, writes
//! and names those files; the chat panel decides what they do (`chat::Panel::prompt_command`, `user_command`).
//!
//! A name is 1 to `MAX_NAME` characters of `a`–`z`, `0`–`9`, `_` and `-`, and never a device name Windows reserves
//! (`con`, `nul`, `com1`…): anything else, a path separator or `..` included, is refused before any file is touched. A
//! file is at most `MAX_BYTES`, read as UTF-8 (a leading byte order mark dropped). A prompt is saved with `create_new`: an
//! existing one is never overwritten (there is no delete either; the user edits or deletes the files). A folder is
//! listed by its `.md` files: a valid name is listed, any other `.md` file is listed as ignored with why, and a command
//! file named like one of Aether's commands is ignored (the built-in always wins).
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The folder of the saved prompts, in the data root.
pub(crate) const PROMPTS: &str = "prompts";
/// The folder of the user's own commands, in the data root.
pub(crate) const COMMANDS: &str = "commands";
/// The longest name.
pub(crate) const MAX_NAME: usize = 40;
/// The largest file read or written.
pub(crate) const MAX_BYTES: usize = 32 * 1024;
/// The text of a command file that the words after `/<nombre>` replace.
pub(crate) const ARGUMENTS: &str = "$ARGUMENTS";
/// Device names Windows reserves whatever the extension: `con.md` is the console, not a file.
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// What a refused name says.
pub(crate) const BAD_NAME: &str = "Nombre no válido: usa de 1 a 40 letras minúsculas sin tilde, números, «-» o «_» (sin rutas ni «..»).";

/// Why a name may not be used, or nothing when it may.
pub(crate) fn valid_name(name: &str) -> Result<(), String> {
    let chars_ok = !name.is_empty() && name.len() <= MAX_NAME && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    let device = RESERVED.contains(&name) || (name.len() == 4 && (name.starts_with("com") || name.starts_with("lpt")) && name.ends_with(|c: char| c.is_ascii_digit()));
    if !chars_ok {
        return Err(BAD_NAME.to_owned());
    }
    if device {
        return Err(format!("«{name}» es un nombre que Windows reserva para un dispositivo; elige otro."));
    }
    Ok(())
}

/// The `.md` files of a folder: the valid names, sorted, and the other `.md` files with why they are ignored.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) names: Vec<String>,
    pub(crate) ignored: Vec<(String, &'static str)>,
}

/// Why a command file is ignored: it is named like one of Aether's commands.
pub(crate) const SHADOWS: &str = "se llama como un comando de Aether, que tiene prioridad";
/// Why a file is ignored: its name is not one a command or a prompt may have.
pub(crate) const NOT_A_NAME: &str = "nombre no válido";

/// The `.md` files of `dir` (none when it does not exist): every valid name, sorted, and the other `.md` files as
/// ignored. A name `builtin` says is one of Aether's commands is ignored too (`SHADOWS`).
pub(crate) fn listing(dir: &Path, builtin: impl Fn(&str) -> bool) -> Listing {
    let mut out = Listing::default();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = file.strip_suffix(".md") else { continue };
        if valid_name(stem).is_err() {
            out.ignored.push((file, NOT_A_NAME));
        } else if builtin(stem) {
            out.ignored.push((file, SHADOWS));
        } else {
            out.names.push(stem.to_owned());
        }
    }
    out.names.sort();
    out.ignored.sort();
    out
}

/// The text of `<dir>/<name>.md`, or one sentence of why not (no such file, too big, not UTF-8).
pub(crate) fn read(dir: &Path, name: &str) -> Result<String, String> {
    valid_name(name)?;
    let path = dir.join(format!("{name}.md"));
    let mut file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(format!("no existe {}", path.display())),
        Err(_) => return Err(format!("no pude leer {}", path.display())),
    };
    let mut bytes = Vec::new();
    // One byte more than allowed tells a file that is too big without reading all of it.
    if Read::by_ref(&mut file).take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).is_err() {
        return Err(format!("no pude leer {}", path.display()));
    }
    if bytes.len() > MAX_BYTES {
        return Err(format!("{} pasa de 32 KB", path.display()));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{} no es texto UTF-8", path.display()))?;
    Ok(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

/// Writes `text` to a new `<dir>/<name>.md` (the folder is created when missing) and returns its path. An existing file
/// is never overwritten; a write that fails halfway removes the file it had just created.
pub(crate) fn save(dir: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    if text.len() > MAX_BYTES {
        return Err("el texto pasa de 32 KB: no se guardó".to_owned());
    }
    std::fs::create_dir_all(dir).map_err(|_| format!("no pude crear la carpeta {}", dir.display()))?;
    let path = dir.join(format!("{name}.md"));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(format!("ya existe {}: no lo sobrescribo; edítalo o bórralo tú, o elige otro nombre", path.display())),
        Err(_) => return Err(format!("no pude escribir {}", path.display())),
    };
    if file.write_all(text.as_bytes()).and_then(|()| file.flush()).is_err() {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(format!("no pude escribir {}", path.display()));
    }
    Ok(path)
}

/// A command file's text with every `$ARGUMENTS` replaced by what was typed after the command (nothing, when nothing
/// was).
pub(crate) fn expand(template: &str, args: &str) -> String {
    template.replace(ARGUMENTS, args.trim())
}
