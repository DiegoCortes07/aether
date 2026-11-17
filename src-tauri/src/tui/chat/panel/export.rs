//! `/export [archivo]` (aether-tui-terminal-manager S12): the current conversation as Markdown, in a new file.
//!
//! Where. Without an argument, `aether-<título-o-id>-<fecha>.md` in the `exports` folder of the data root the TUI
//! already uses (next to the database; never the working directory), with `-2`, `-3`… when that name is taken. A
//! relative argument resolves against that same folder and cannot leave it (`..` is refused); an absolute one is used
//! as typed, in a folder that must exist. A name without an extension gets `.md`.
//!
//! Never overwrites: every file is opened with `create_new`, so an existing one is refused (or, for the default name,
//! skipped), with no check-then-write gap. A write that fails halfway removes the file it had just created.
use crate::aether::conversation::Conversation;
use crate::persistence::AetherTurn;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

/// Names tried for the default file before giving up.
const DEFAULT_TRIES: usize = 100;
/// Characters of a title in a file name.
const SLUG_CHARS: usize = 40;

/// The conversation as Markdown: a header (title, id, date, provider and model, turns), then every turn oldest first.
/// `engine` is the line `/status` gives for the provider (`Proveedor: … · modelo: …`).
pub(super) fn markdown(conversation: &Conversation, turns: &[AetherTurn], engine: &str, now: u64) -> String {
    let mut out = format!(
        "# {}\n\n- Conversación: `{}`\n- Exportada: {}\n- {}\n- Turnos: {}\n\n---\n",
        conversation.title, conversation.id, crate::assistant::fmt_utc(now), engine, turns.len(),
    );
    for t in turns {
        let (who, text) = if t.role == "user" { ("Tú", t.text.clone()) } else { ("AETHER", crate::tui::chat::say_text(&t.text)) };
        out.push_str(&format!("\n### {who} · {}\n\n{}\n", crate::assistant::fmt_utc(t.ts), text.trim_end()));
    }
    out
}

/// Writes `text` to a new file (see the module doc) and returns its absolute path. `Err` is one sentence.
pub(super) fn write(dir: &Path, typed: Option<&str>, conversation: &Conversation, text: &str, now: u64) -> Result<PathBuf, String> {
    match typed {
        None => {
            std::fs::create_dir_all(dir).map_err(|_| format!("no pude crear la carpeta {}", dir.display()))?;
            let base = format!("aether-{}-{}", slug(&conversation.title, &conversation.id), &crate::assistant::fmt_utc(now)[..10]);
            for n in 1..=DEFAULT_TRIES {
                let name = if n == 1 { format!("{base}.md") } else { format!("{base}-{n}.md") };
                match create(&dir.join(name), text) {
                    Err(Create::Exists) => continue,
                    other => return other.map_err(|e| e.sentence()),
                }
            }
            Err(format!("ya hay {DEFAULT_TRIES} exportaciones de hoy con ese nombre en {}; escribe /export <archivo>", dir.display()))
        }
        Some(typed) => {
            let inside = !Path::new(typed.trim()).is_absolute();
            let path = resolve(dir, typed)?;
            let parent = path.parent().map(Path::to_path_buf).unwrap_or_else(|| dir.to_path_buf());
            if inside {
                std::fs::create_dir_all(&parent).map_err(|_| format!("no pude crear la carpeta {}", parent.display()))?;
            } else if !parent.is_dir() {
                return Err(format!("la carpeta {} no existe", parent.display()));
            }
            create(&path, text).map_err(|e| match e {
                Create::Exists => format!("ya existe {}: no lo sobrescribo; elige otro nombre", path.display()),
                other => other.sentence(),
            })
        }
    }
}

/// The path `typed` names: absolute as typed, relative inside `dir` (never above it); `.md` added when it has no
/// extension.
fn resolve(dir: &Path, typed: &str) -> Result<PathBuf, String> {
    let typed_path = Path::new(typed.trim());
    let mut path = if typed_path.is_absolute() {
        typed_path.to_path_buf()
    } else {
        if typed_path.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err("una ruta relativa se guarda dentro de la carpeta exports y no puede salir de ella; escribe una ruta absoluta".to_owned());
        }
        dir.join(typed_path)
    };
    if path.file_name().is_none() { return Err("falta el nombre del archivo".to_owned()); }
    if path.extension().is_none() { path.set_extension("md"); }
    Ok(std::path::absolute(&path).unwrap_or(path))
}

enum Create {
    Exists,
    Failed(PathBuf),
}

impl Create {
    fn sentence(self) -> String {
        match self {
            Create::Exists => "ese archivo ya existe: no lo sobrescribo".to_owned(),
            Create::Failed(path) => format!("no pude escribir {}", path.display()),
        }
    }
}

/// A new file at `path` with `text`; never an existing one.
fn create(path: &Path, text: &str) -> Result<PathBuf, Create> {
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(Create::Exists),
        Err(_) => return Err(Create::Failed(path.to_path_buf())),
    };
    if file.write_all(text.as_bytes()).and_then(|()| file.flush()).is_err() {
        drop(file);
        // Only the file this call created goes: it was new a moment ago.
        let _ = std::fs::remove_file(path);
        return Err(Create::Failed(path.to_path_buf()));
    }
    Ok(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// A title as part of a file name: lowercase ASCII letters and digits joined by `-` (accents dropped from their letter),
/// at most `SLUG_CHARS`; the id when nothing is left. Never a reserved Windows name: it always follows `aether-`.
fn slug(title: &str, id: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= SLUG_CHARS { break; }
    }
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() || out == "sin-titulo" { id.to_owned() } else { out }
}

#[cfg(test)]
mod tests;
