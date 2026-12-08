//! Opening and saving one file of «Cambios» (docs/aether-changes.md, «Modelo de edición» and «Seguridad»).
//!
//! The user edits here, never the model. A save happens only in a folder of the user's working roots (or a worktree that
//! a repository in them lists), only over an existing text file that passes the write guards of `edit::paths`, and only
//! while the bytes on disk are still the ones the edit started from. Nothing is created, committed or reformatted.
use super::super::edit::{patch, paths};
use super::super::workspace::{self, Runner};
use std::path::{Path, PathBuf};

/// The largest file the editor opens or writes.
pub(crate) const MAX_BYTES: usize = 1024 * 1024;

const DENIED: &str = "Esa carpeta no está en tus raíces de trabajo ni es un proyecto observado.";
const NOT_EDITABLE: &str = "Esa carpeta está fuera de tus raíces de trabajo: aquí solo se puede ver. /roots add la añade.";
const GONE: &str = "El archivo ya no existe en disco.";
const TOO_LARGE: &str = "El archivo supera 1 MiB: edítalo en tu editor.";
const NOT_TEXT: &str = "No es texto UTF-8: no se edita aquí.";
const MOVED: &str = "La ruta del archivo cambió: no se guardó nada.";

/// What a folder is checked against: the user's working roots, and the projects the events named (to look only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) roots: Vec<String>,
    pub(crate) seen: Vec<String>,
}

/// A guard's reason as a sentence of the interface.
pub(super) fn sentence(reason: &str) -> String {
    let mut chars = reason.chars();
    let first: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}.", chars.as_str())
}

/// Without the verbatim prefix of Windows, so the path passes the folder guard again.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_string_lossy().strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')) {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

/// The folder with this system's separators (git answers with `/` on Windows too).
fn native(folder: &Path) -> String {
    let text = folder.to_string_lossy();
    if cfg!(windows) { text.replace('/', "\\") } else { text.into_owned() }
}

/// The real path of a folder the user may look at: inside a root, or a project seen in the events.
pub(crate) fn readable(folder: &Path, access: &Access) -> Result<PathBuf, String> {
    super::guarded(&native(folder), &access.roots, &access.seen).map(plain).ok_or_else(|| DENIED.to_owned())
}

/// The real path of a folder whose files the user may edit: inside a root, or a linked worktree that its repository,
/// itself inside a root, lists as its own. What a worktree says about itself authorizes nothing. Runs git: blocking.
pub(crate) fn editable(runner: &dyn Runner, folder: &Path, roots: &[String]) -> Result<PathBuf, String> {
    let text = native(folder);
    if let Some(real) = super::guarded(&text, roots, &[]) {
        return Ok(plain(real));
    }
    let refused = || NOT_EDITABLE.to_owned();
    // Every guard but the roots' (network, secrets, links, too broad); then the repository has to vouch for it.
    let real = super::guarded(&text, &[], std::slice::from_ref(&text)).map(plain).ok_or_else(refused)?;
    let source = workspace::worktree_project(&real).filter(|w| w.path == real).ok_or_else(refused)?.parent;
    let source = super::guarded(&source.to_string_lossy(), roots, &[]).map(plain).ok_or_else(refused)?;
    let Ok((0, listed)) = super::git(runner, &source, &["worktree", "list", "--porcelain", "-z"]) else { return Err(refused()) };
    listed
        .split('\0')
        .filter_map(|field| field.strip_prefix("worktree "))
        .any(|path| workspace::real_path(Path::new(path)).is_ok_and(|path| path == real))
        .then_some(real)
        .ok_or_else(refused)
}

/// The real path of an existing file of `root` that passes the write guards.
pub(super) fn plain_file(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    if let paths::PathGuard::Refuse(why) = paths::classify_write_path(root, rel) {
        return Err(sentence(why.message()));
    }
    if std::fs::symlink_metadata(root.join(rel)).is_err() {
        return Err(GONE.to_owned());
    }
    paths::validate_existing_file_on_disk(root, rel).map_err(|why| sentence(why.message()))
}

/// How a line ends. Each line keeps its own, so a line nobody touches goes back to disk byte for byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The last line: nothing after it.
    None,
    Lf,
    CrLf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextLine {
    pub(crate) text: String,
    pub(crate) end: End,
}

/// An open file. The last line always ends in nothing, so a file that ends in a line break has an empty last line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Document {
    pub(crate) root: PathBuf,
    pub(crate) rel: String,
    /// What was on disk when it was opened or last saved: a save needs it to be there still.
    pub(crate) base: Vec<u8>,
    pub(crate) bom: bool,
    pub(crate) lines: Vec<TextLine>,
}

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// The lines of `bytes`, and whether they start with a BOM.
pub(crate) fn split(bytes: &[u8]) -> Result<(bool, Vec<TextLine>), String> {
    if bytes.len() > MAX_BYTES {
        return Err(TOO_LARGE.to_owned());
    }
    if paths::is_binary_bytes(bytes) {
        return Err(NOT_TEXT.to_owned());
    }
    let bom = bytes.starts_with(BOM);
    let text = std::str::from_utf8(if bom { &bytes[BOM.len()..] } else { bytes }).map_err(|_| NOT_TEXT.to_owned())?;
    let mut lines: Vec<TextLine> = text
        .split_inclusive('\n')
        .map(|line| match (line.strip_suffix("\r\n"), line.strip_suffix('\n')) {
            (Some(text), _) => TextLine { text: text.to_owned(), end: End::CrLf },
            (None, Some(text)) => TextLine { text: text.to_owned(), end: End::Lf },
            (None, None) => TextLine { text: line.to_owned(), end: End::None },
        })
        .collect();
    if lines.last().is_none_or(|line| line.end != End::None) {
        lines.push(TextLine { text: String::new(), end: End::None });
    }
    Ok((bom, lines))
}

/// The bytes of `lines`.
pub(crate) fn join<'a>(bom: bool, lines: impl Iterator<Item = (&'a str, End)>) -> Vec<u8> {
    let mut out = if bom { BOM.to_vec() } else { Vec::new() };
    for (text, end) in lines {
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(match end {
            End::None => b"".as_slice(),
            End::Lf => b"\n",
            End::CrLf => b"\r\n",
        });
    }
    out
}

/// Opens `rel` of `folder` to edit it. Blocking.
pub(crate) fn open(runner: &dyn Runner, folder: &Path, rel: &str, roots: &[String]) -> Result<Document, String> {
    let root = editable(runner, folder, roots)?;
    let base = read(&plain_file(&root, Path::new(rel))?)?;
    let (bom, lines) = split(&base)?;
    Ok(Document { root, rel: rel.to_owned(), base, bom, lines })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)).map_err(|_| "No se pudo leer el archivo.".to_owned())?;
    if bytes.len() > MAX_BYTES { Err(TOO_LARGE.to_owned()) } else { Ok(bytes) }
}

/// Why nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotSaved {
    /// The file on disk is not the one the edit started from; these are its bytes now.
    Conflict(Vec<u8>),
    Refused(String),
}

impl From<String> for NotSaved {
    fn from(why: String) -> Self {
        Self::Refused(why)
    }
}

/// Writes `bytes` over `rel` of `folder` when the file there still holds `base`. The permission and the path are checked
/// again, and the comparison is the last thing before the replacement, with the new file already on disk. Blocking.
pub(crate) fn save(runner: &dyn Runner, folder: &Path, rel: &str, base: &[u8], bytes: &[u8], roots: &[String]) -> Result<(), NotSaved> {
    if bytes.len() > MAX_BYTES {
        return Err(NotSaved::Refused(TOO_LARGE.to_owned()));
    }
    if paths::is_binary_bytes(bytes) {
        return Err(NotSaved::Refused(NOT_TEXT.to_owned()));
    }
    let root = editable(runner, folder, roots)?;
    let path = plain_file(&root, Path::new(rel))?;
    let unchanged = || -> Result<(), NotSaved> {
        let now = read(&path)?;
        // One that stopped being text is not a version to choose between.
        match now == base {
            true => Ok(()),
            false if paths::is_binary_bytes(&now) => Err(NotSaved::Refused(NOT_TEXT.to_owned())),
            false => Err(NotSaved::Conflict(now)),
        }
    };
    unchanged()?;
    if bytes == base {
        return Ok(());
    }
    patch::write_atomic_when(&path, bytes, |new| {
        keep_mode(&path, new)?;
        // The path may have become a link to somewhere else since it was checked.
        if plain_file(&root, Path::new(rel))? != path {
            return Err(NotSaved::Refused(MOVED.to_owned()));
        }
        unchanged()
    })
}

/// The replacement is a new file: it takes the mode of the one it replaces, so an executable script stays one.
#[cfg(unix)]
fn keep_mode(old: &Path, new: &Path) -> Result<(), String> {
    std::fs::metadata(old).and_then(|meta| std::fs::set_permissions(new, meta.permissions())).map_err(|_| "No se pudieron conservar los permisos del archivo.".to_owned())
}

#[cfg(not(unix))]
fn keep_mode(_old: &Path, _new: &Path) -> Result<(), String> {
    Ok(())
}

/// The bytes of an open file now, for an early warning: a save checks by itself. Blocking.
pub(crate) fn on_disk(root: &Path, rel: &str) -> Result<Vec<u8>, String> {
    read(&plain_file(root, Path::new(rel))?)
}
