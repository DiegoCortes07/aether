//! Explicit whole-file staging and commit selections for the local Git chat flow.

use crate::aether::Aether;
use ring::digest::{Context, SHA256};
use serde_json::Value;
use std::{
    io::Read,
    path::Path,
    process::Command,
};

const MAX_PATHS: usize = 32;
const MAX_PATH_BYTES: usize = 1024;
const MAX_MESSAGE_BYTES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether::processes) struct Selection {
    command: String,
    paths: Vec<String>,
    message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether::processes) struct Fingerprint {
    entries: Vec<Vec<u8>>,
}

impl Selection {
    pub(in crate::aether::processes) fn parse(
        command: &str,
        paths: Option<&Value>,
        message: Option<&Value>,
    ) -> Result<Self, String> {
        if command != "git add" && command != "git commit" {
            return Err("Solo se admite git add o git commit.".into());
        }
        let values = paths.and_then(Value::as_array).ok_or("Selecciona archivos explícitos.")?;
        if values.is_empty() || values.len() > MAX_PATHS {
            return Err("Selecciona entre 1 y 32 archivos.".into());
        }
        let mut selected = Vec::with_capacity(values.len());
        for value in values {
            let path = value.as_str().ok_or("Cada ruta debe ser texto.")?;
            if path.len() > MAX_PATH_BYTES || path.starts_with('-') || path.contains(['\\', '*', '?', '[', ']'])
                || path.chars().any(unsafe_character) || Aether::is_secret_or_unsafe_for_audit(path)
                || crate::assistant::redact(path) != path
                || path.split('/').any(|s| s.is_empty() || s.trim() != s || s.ends_with('.') || s.eq_ignore_ascii_case(".git"))
            {
                return Err("Usa rutas relativas de archivos concretos, sin secretos, comodines ni opciones.".into());
            }
            if selected.iter().any(|existing| existing == path) {
                return Err("No repitas archivos en la selección.".into());
            }
            selected.push(path.to_owned());
        }
        if selected.iter().map(String::len).sum::<usize>() > 4096 {
            return Err("La lista de archivos es demasiado larga para revisarla en una sola confirmación.".into());
        }
        let message = if command == "git commit" {
            let value = message.and_then(Value::as_str).ok_or("Escribe un mensaje para el commit.")?;
            if value.is_empty()
                || value.len() > MAX_MESSAGE_BYTES
                || value.trim() != value
                || value.chars().any(unsafe_character)
                || crate::assistant::redact(value) != value
                || value.starts_with('-')
            {
                return Err("El mensaje del commit debe ser una sola línea segura (máximo 500 bytes).".into());
            }
            Some(value.to_owned())
        } else {
            if message.is_some() {
                return Err("git add no admite mensaje de commit.".into());
            }
            None
        };
        Ok(Self { command: command.to_owned(), paths: selected, message })
    }

    pub(super) fn is_commit(&self) -> bool { self.message.is_some() }

    pub(super) fn paths(&self) -> &[String] { &self.paths }

    pub(in crate::aether::processes) fn display(&self) -> String {
        let unit = if self.paths.len() == 1 { "archivo" } else { "archivos" };
        format!("{} ({} {unit})", self.command, self.paths.len())
    }

    pub(in crate::aether::processes) fn details(&self) -> Vec<(String, String)> {
        let mut details: Vec<_> = self.paths.iter().map(|path| ("Archivo".into(), path.clone())).collect();
        if let Some(message) = &self.message { details.push(("Mensaje".into(), message.clone())); }
        details
    }

    // Porcelain v2 already binds the HEAD/index blob IDs and all three modes.
    // Status letters alone would miss an edit between the proposal and approval.
    pub(super) fn inspect(&self, root: &Path, status: &str) -> Result<Fingerprint, String> {
        let records = parse_status(status)?;
        let mut entries = Vec::with_capacity(self.paths.len());
        for path in &self.paths {
            let &(xy, record) = records.get(path.as_str())
                .ok_or("Selecciona solo archivos con cambios visibles en Git.")?;
            if xy == "??" {
                if self.message.is_some() { return Err(format!("Primero prepara el archivo con git add: {path}")); }
            } else if !xy.starts_with('.') && !xy.ends_with('.') {
                return Err(format!("Hay cambios preparados y sin preparar en {path}. No sustituiré tu selección parcial."));
            }
            // Replacing a tracked directory with a file (or vice versa) can make a literal
            // pathspec include descendants too. Never approve a wider selection.
            let prefix = format!("{path}/");
            if records.keys().any(|name| name.starts_with(&prefix)) {
                return Err("La selección también afectaría a otras rutas.".into());
            }
            let mut digest = Context::new(&SHA256);
            digest.update(record.as_bytes());
            fingerprint_file(&mut digest, root, path, xy.contains('D'))?;
            entries.push(digest.finish().as_ref().to_vec());
        }
        Ok(Fingerprint { entries })
    }

    /// Add selected paths literally, or create a commit from only the selected paths.
    pub(in crate::aether::processes) fn configure(&self, command: &mut Command) {
        command.env("GIT_ALLOW_PROTOCOL", "");
        if self.command == "git add" {
            command.arg("--literal-pathspecs").arg("add").arg("--");
            command.args(&self.paths);
        } else {
            command.arg("--literal-pathspecs").args(["commit", "--only", "--no-gpg-sign", "--cleanup=verbatim"])
                .arg("-m").arg(self.message.as_deref().expect("commit selections require a message"))
                .arg("--").args(&self.paths);
        }
    }
}

fn unsafe_character(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{fffd}')
}

fn parse_status(status: &str) -> Result<std::collections::HashMap<&str, (&str, &str)>, String> {
    let mut result = std::collections::HashMap::new();
    for record in status.split_terminator('\0') {
        let (path, xy) = if let Some(path) = record.strip_prefix("? ") {
            (path, "??")
        } else {
            // The caller disables rename detection. Reject unmerged entries and malformed output.
            let fields: Vec<_> = record.splitn(9, ' ').collect();
            if fields.len() != 9 || fields[0] != "1" || fields[1].len() != 2 || fields[2] != "N..." {
                return Err("No pude confirmar el estado de Git. Revisa si hay conflictos o submódulos.".into());
            }
            (fields[8], fields[1])
        };
        if result.insert(path, (xy, record)).is_some() { return Err("Estado de Git ambiguo.".into()); }
    }
    Ok(result)
}

fn fingerprint_file(digest: &mut Context, root: &Path, relative: &str, deleted: bool) -> Result<(), String> {
    let mut current = root.to_owned();
    for part in relative.split('/') {
        current.push(part);
        let meta = match std::fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if deleted && error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(format!("No pude leer el archivo seleccionado: {relative}")),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { return Err("No se admiten puntos de reanálisis.".into()); }
        }
        if meta.is_symlink() { return Err("No se admiten enlaces simbólicos.".into()); }
        if !meta.is_dir() && !meta.is_file() { return Err("Solo se admiten archivos normales.".into()); }
    }
    if deleted || !current.is_file() { return Err(format!("No es un archivo seleccionable: {relative}")); }
    let mut file = std::fs::File::open(current).map_err(|_| "No pude abrir el archivo seleccionado.")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Untracked records do not include the executable bit.
        let meta = file.metadata().map_err(|_| "No pude comprobar los permisos del archivo.")?;
        digest.update(&meta.permissions().mode().to_le_bytes());
    }
    let mut buffer = [0u8; 16384];
    loop {
        let count = file.read(&mut buffer).map_err(|_| "No pude comprobar el contenido seleccionado.")?;
        if count == 0 { break; }
        digest.update(&buffer[..count]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn add(paths: Value) -> Result<Selection, String> { Selection::parse("git add", Some(&paths), None) }

    #[test]
    fn parses_literal_paths_with_spaces_and_rejects_unsafe_selections() {
        assert_eq!(add(json!(["src/a file.rs", "docs/read me.md"])).unwrap().paths, vec!["src/a file.rs", "docs/read me.md"]);
        for paths in [json!([]), json!("file"), json!(["../outside"]), json!(["/absolute"]), json!(["-f"]), json!(["folder/"]), json!([".ssh/key"]), json!([".env"]), json!(["*"]), json!([":(glob)**"]), json!(["a/./b"]), json!(["same", "same"])] {
            assert!(add(paths).is_err());
        }
        assert!(Selection::parse("git push", Some(&json!(["x"])), None).is_err());
    }

    #[test]
    fn commit_requires_a_single_line_message_and_add_rejects_one() {
        assert!(Selection::parse("git commit", Some(&json!(["file"])), None).is_err());
        for message in ["", "two\nlines", "-amend"] {
            assert!(Selection::parse("git commit", Some(&json!(["file"])), Some(&json!(message))).is_err());
        }
        assert!(Selection::parse("git add", Some(&json!(["file"])), Some(&json!("message"))).is_err());
        assert!(Selection::parse("git commit", Some(&json!(["file"])), Some(&json!("feat: add file"))).is_ok());
    }

    #[test]
    fn display_hides_paths_and_message_while_details_lists_them() {
        let selection = Selection::parse("git commit", Some(&json!(["private name.txt"])), Some(&json!("feat: safe"))).unwrap();
        assert!(!selection.display().contains("private name.txt"));
        assert!(!selection.display().contains("feat: safe"));
        assert_eq!(selection.details(), vec![("Archivo".into(), "private name.txt".into()), ("Mensaje".into(), "feat: safe".into())]);
    }

    #[test]
    fn configures_only_the_exact_literal_selection() {
        for (selection, expected) in [
            (Selection::parse("git add", Some(&json!(["a file", "b"])), None).unwrap(), vec!["--literal-pathspecs", "add", "--", "a file", "b"]),
            (Selection::parse("git commit", Some(&json!(["a file"])), Some(&json!("feat: selected"))).unwrap(), vec!["--literal-pathspecs", "commit", "--only", "--no-gpg-sign", "--cleanup=verbatim", "-m", "feat: selected", "--", "a file"]),
        ] {
            let mut command = Command::new("git");
            selection.configure(&mut command);
            assert_eq!(command.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>(), expected);
            assert_eq!(command.get_envs().find(|(key, _)| *key == "GIT_ALLOW_PROTOCOL").unwrap().1.unwrap(), "");
        }
    }

    #[test]
    fn parses_porcelain_v2_selected_file_status_and_rejects_renames() {
        let parsed = parse_status("1 .M N... 100644 100644 100644 abc def src/a file.rs\0? new file.rs\0").unwrap();
        assert_eq!(parsed["src/a file.rs"].0, ".M");
        assert_eq!(parsed["new file.rs"].0, "??");
        assert!(parse_status("2 R. N... 100644 100644 100644 abc def R100 new old\0old\0").is_err());
    }

    #[test]
    fn never_replace_a_partial_selection_or_commit_an_untracked_file() {
        let paths = json!(["file"]);
        let commit = Selection::parse("git commit", Some(&paths), Some(&json!("fix: selected"))).unwrap();
        let mixed = "1 MM N... 100644 100644 100644 abc def file\0";
        for action in [add(paths).unwrap(), commit.clone()] {
            assert!(action.inspect(Path::new("unused"), mixed).unwrap_err().contains("sin preparar"));
        }
        assert!(commit.inspect(Path::new("unused"), "? file\0").unwrap_err().contains("git add"));
    }
}
