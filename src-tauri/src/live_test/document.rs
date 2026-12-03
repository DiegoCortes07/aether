//! Bind an existing approved local file, then open only that file on explicit request.

use crate::aether::{
    edit::paths::{classify_write_path, relative_to_project, PathGuard},
    workspace::root_is_acceptable,
};
use crate::assistant::lookups::{denied_anywhere, secretish};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const UNSAFE: &str = "La ruta no es un documento local seguro dentro de una raíz aprobada.";
const MISSING: &str = "El documento no existe o no se pudo comprobar.";
const FORMAT: &str =
    "Formato no permitido para revisión: usa HTML, MD, PDF, PPTX, DOCX, PNG, JPG o JPEG.";
const CHANGED: &str = "El documento cambió desde la propuesta; vuelve a proponer la revisión.";
const OPEN_FAILED: &str = "No se pudo abrir el documento con la aplicación predeterminada.";
const EXTENSIONS: &[&str] = &["html", "md", "pdf", "pptx", "docx", "png", "jpg", "jpeg"];

/// Keep the original object alive to prevent recycling its file ID after replacement.
/// A binding is process-local and is never saved in a plan, journal or history payload.
#[derive(Clone)]
pub(super) struct Binding {
    path: PathBuf,
    original: Arc<File>,
    identity: Identity,
    digest: [u8; 32],
}

impl std::fmt::Debug for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentBinding").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    volume: u64,
    file_id: u128,
    // The filesystem's change time (not the user-settable modification time).
    changed: i128,
    modified: std::time::SystemTime,
    length: u64,
}

#[cfg(test)]
fn validate(path: &str, roots: &[String]) -> Result<PathBuf, String> {
    bind(path, roots).map(|binding| binding.path)
}

pub(super) fn bind(path: &str, roots: &[String]) -> Result<Binding, String> {
    let path = eligible(path, roots)?;
    let file = open_for_identity(&path, false)?;
    let identity = check_handle(&file, &path)?;
    let digest = content_digest(&file, &path, identity)?;
    Ok(Binding {
        path,
        original: Arc::new(file),
        identity,
        digest,
    })
}

impl Binding {
    pub(super) fn revalidate(&self, roots: &[String]) -> Result<(), String> {
        self.current(roots, false).map(drop)
    }

    /// Plain paths cannot invoke the OS opener. The caller must hold the approved binding and
    /// run this on its explicit-open worker, not while rendering or handling a chat message.
    pub(super) fn open(&self, roots: &[String]) -> Result<(), String> {
        self.open_with(roots, open_default)
    }

    fn current(&self, roots: &[String], pin: bool) -> Result<File, String> {
        let file = self.checked_handle(roots, pin)?;
        if content_digest(&file, &self.path, self.identity)? != self.digest {
            return Err(CHANGED.into());
        }
        Ok(file)
    }

    fn checked_handle(&self, roots: &[String], pin: bool) -> Result<File, String> {
        let path = eligible(self.path.to_str().ok_or(UNSAFE)?, roots)?;
        if path != self.path {
            return Err(CHANGED.into());
        }
        let file = open_for_identity(&path, pin)?;
        // Reading the original identity again also catches a new hardlink to it.
        if check_handle(&file, &path)? != self.identity
            || file_identity(&self.original)? != self.identity
        {
            return Err(CHANGED.into());
        }
        Ok(file)
    }

    fn open_with(
        &self,
        roots: &[String],
        opener: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        // Reject a now-unapproved root before touching the path or pinning its parents.
        #[cfg(windows)]
        let _checked = self.checked_handle(roots, false)?;
        #[cfg(windows)]
        let _ancestors = pin_ancestors(&self.path)?;
        let _guard = self.current(roots, true)?;
        opener(&self.path)
    }
}

fn valid_local_path(text: &str) -> bool {
    let path = Path::new(text);
    if text.is_empty()
        || text.len() > 4096
        || !text.chars().all(super::safe_char)
        || !path.is_absolute()
        || text.starts_with('\\')
        || text.starts_with("//")
        || (!cfg!(windows) && text.contains('\\'))
        || denied_anywhere(path)
    {
        return false;
    }
    #[cfg(windows)]
    if crate::verify::exec::location_problem(path, &crate::terminal::sys::is_remote_drive).is_some()
    {
        return false;
    }
    path.components().all(|part| match part {
        Component::ParentDir => false,
        Component::Normal(name) => name.to_str().is_some_and(|name| {
            !name.ends_with(['.', ' '])
                && !name.contains(':')
                && !secretish(name)
                && !crate::assistant::SECRET_PREFIXES
                    .iter()
                    .any(|(prefix, len)| name.len() >= *len && name.starts_with(prefix))
                && !windows_device_name(name)
        }),
        _ => true,
    })
}

fn windows_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|digit| {
            matches!(
                digit,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn eligible(text: &str, roots: &[String]) -> Result<PathBuf, String> {
    if !valid_local_path(text) || text.ends_with(['/', '\\']) {
        return Err(UNSAFE.into());
    }
    let requested = Path::new(text);
    check_extension(requested)?;
    // Establish proposed lexical membership *before* any filesystem access to the candidate.
    let approved: Vec<_> = roots
        .iter()
        .filter_map(|entry| {
            if !valid_local_path(entry) {
                return None;
            }
            let root = Path::new(entry);
            let rel = relative_to_project(root, requested);
            if rel == requested || classify_write_path(root, rel) != PathGuard::Ok {
                return None;
            }
            if !plain_chain(root).ok()?.is_dir() {
                return None;
            }
            let canonical = root_is_acceptable(entry).ok()?;
            (canonical == root).then_some(canonical)
        })
        .collect();
    if approved.is_empty() {
        return Err(UNSAFE.into());
    }
    if !plain_chain(requested)?.is_file() {
        return Err(MISSING.into());
    }
    let real = shell_path(&requested.canonicalize().map_err(|_| MISSING)?)?;
    if !real.to_str().is_some_and(valid_local_path) {
        return Err(UNSAFE.into());
    }
    check_extension(&real)?;
    // Canonical path comparisons remain component-exact, including case in NTFS directories
    // opted into case-sensitive behavior. Use the raw path comparison only as an early filter.
    if !approved.iter().any(|root| {
        real.strip_prefix(root)
            .ok()
            .is_some_and(|rel| classify_write_path(root, rel) == PathGuard::Ok)
    }) {
        return Err(UNSAFE.into());
    }
    Ok(real)
}

fn check_extension(path: &Path) -> Result<(), String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| {
            EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
        .map(|_| ())
        .ok_or_else(|| FORMAT.into())
}

fn plain(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            // FILE_ATTRIBUTE_REPARSE_POINT
            return false;
        }
    }
    true
}

fn plain_chain(path: &Path) -> Result<Metadata, String> {
    let mut prefix = PathBuf::new();
    let mut last = None;
    for part in path.components() {
        prefix.push(part.as_os_str());
        if let Component::Normal(_) = part {
            let meta = fs::symlink_metadata(&prefix).map_err(|_| MISSING)?;
            if !plain(&meta) {
                return Err(UNSAFE.into());
            }
            last = Some(meta);
        }
    }
    last.ok_or_else(|| UNSAFE.into())
}

fn shell_path(path: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        if crate::verify::exec::location_problem(path, &crate::terminal::sys::is_remote_drive)
            .is_some()
        {
            return Err(UNSAFE.into());
        }
        let text = path.to_str().ok_or(UNSAFE)?;
        return Ok(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text)));
    }
    #[cfg(not(windows))]
    Ok(path.to_path_buf())
}

fn check_handle(file: &File, path: &Path) -> Result<Identity, String> {
    let meta = file.metadata().map_err(|_| MISSING)?;
    if !plain(&meta) || !meta.is_file() || shell_path(&opened_path(file)?)? != path {
        return Err(UNSAFE.into());
    }
    file_identity(file)
}

/// File timestamps can collide even for two different revisions. Read only the checked
/// regular file, never more than the approved length plus one byte, in constant space.
fn content_digest(checked: &File, path: &Path, expected: Identity) -> Result<[u8; 32], String> {
    use std::io::Read;
    let reader = readable_handle(checked, path)?;
    if check_handle(&reader, path)? != expected {
        return Err(CHANGED.into());
    }
    let mut input = reader.take(expected.length.saturating_add(1));
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0_u8; 32 * 1024];
    let mut length = 0_u64;
    loop {
        let count = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(MISSING.into()),
        };
        hash.update(&buffer[..count]);
        length += count as u64;
    }
    if length != expected.length || file_identity(input.get_ref())? != expected {
        return Err(CHANGED.into());
    }
    Ok(hash
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 is 32 bytes"))
}

#[cfg(target_os = "linux")]
fn readable_handle(checked: &File, _: &Path) -> Result<File, String> {
    use std::os::fd::AsRawFd;
    // Reopen the already-validated O_PATH descriptor, not a potentially changed pathname.
    File::open(format!("/proc/self/fd/{}", checked.as_raw_fd())).map_err(|_| MISSING.into())
}

#[cfg(not(target_os = "linux"))]
fn readable_handle(_: &File, path: &Path) -> Result<File, String> {
    // On Windows the pinned handle has GENERIC_READ and opens reparse points themselves.
    // Its path and identity are checked before any bytes are read.
    open_for_identity(path, true)
}

#[cfg(target_os = "linux")]
fn open_for_identity(path: &Path, _pin: bool) -> Result<File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_PATH avoids opening device/FIFO contents even if something replaces the leaf during
    // validation. With O_NOFOLLOW, a raced-in symlink yields a symlink handle, which we refuse.
    const O_PATH: i32 = 0o10000000;
    const O_NOFOLLOW: i32 = 0o400000;
    OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH | O_NOFOLLOW)
        .open(path)
        .map_err(|_| MISSING.into())
}

#[cfg(target_os = "linux")]
fn opened_path(file: &File) -> Result<PathBuf, String> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| MISSING.into())
}

#[cfg(target_os = "linux")]
fn file_identity(file: &File) -> Result<Identity, String> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().map_err(|_| MISSING)?;
    if meta.nlink() != 1 {
        return Err(UNSAFE.into()); // Another name might be a credential or be outside the root.
    }
    Ok(Identity {
        volume: meta.dev(),
        file_id: meta.ino().into(),
        changed: i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec()),
        modified: meta.modified().map_err(|_| MISSING)?,
        length: meta.len(),
    })
}

#[cfg(windows)]
fn open_for_identity(path: &Path, pin: bool) -> Result<File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 1 | 2;
    const FILE_SHARE_DELETE: u32 = 4;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    OpenOptions::new()
        .access_mode(if pin {
            GENERIC_READ
        } else {
            FILE_READ_ATTRIBUTES
        })
        .share_mode(FILE_SHARE_READ_WRITE | if pin { 0 } else { FILE_SHARE_DELETE })
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| MISSING.into())
}

#[cfg(windows)]
fn pin_ancestors(path: &Path) -> Result<Vec<File>, String> {
    // Pin from the drive root downward. Omitting FILE_SHARE_DELETE prevents renaming or
    // replacing these path components until ShellExecuteW accepts the request.
    let dirs: Vec<_> = path.ancestors().skip(1).collect();
    dirs.into_iter()
        .rev()
        .map(|dir| {
            let file = open_for_identity(dir, true)?;
            let meta = file.metadata().map_err(|_| MISSING)?;
            if !meta.is_dir() || !plain(&meta) || shell_path(&opened_path(&file)?)? != dir {
                return Err(UNSAFE.into());
            }
            Ok(file)
        })
        .collect()
}

#[cfg(windows)]
fn opened_path(file: &File) -> Result<PathBuf, String> {
    use std::{
        ffi::{c_void, OsString},
        os::windows::{ffi::OsStringExt, io::AsRawHandle},
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(
            file: *mut c_void,
            text: *mut u16,
            len: u32,
            flags: u32,
        ) -> u32;
    }
    let mut text = vec![0_u16; 32768];
    // SAFETY: the file keeps the handle live, and the buffer is writable for len UTF-16 units.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            text.as_mut_ptr(),
            text.len() as u32,
            0,
        )
    } as usize;
    if len == 0 || len >= text.len() {
        return Err(MISSING.into());
    }
    Ok(PathBuf::from(OsString::from_wide(&text[..len])))
}

#[cfg(windows)]
fn file_identity(file: &File) -> Result<Identity, String> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct FileIdInfo {
        volume: u64,
        file_id: [u8; 16],
    }
    #[repr(C)]
    #[derive(Default)]
    struct FileStandardInfo {
        allocation_size: i64,
        end_of_file: i64,
        number_of_links: u32,
        delete_pending: u8,
        directory: u8,
    }
    #[repr(C)]
    #[derive(Default)]
    struct FileBasicInfo {
        creation: i64,
        last_access: i64,
        last_write: i64,
        change: i64,
        attributes: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            out: *mut c_void,
            size: u32,
        ) -> i32;
    }
    fn query<T>(file: &File, class: i32, out: &mut T) -> bool {
        // SAFETY: the structure layout matches this class, and the call borrows a live handle.
        unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                class,
                std::ptr::from_mut(out).cast(),
                std::mem::size_of::<T>() as u32,
            ) != 0
        }
    }
    let mut id = FileIdInfo::default();
    let mut standard = FileStandardInfo::default();
    let mut basic = FileBasicInfo::default();
    if !query(file, 18, &mut id)
        || !query(file, 1, &mut standard)
        || !query(file, 0, &mut basic)
        || id.file_id == [0; 16]
    {
        return Err(MISSING.into());
    }
    if standard.number_of_links != 1 || standard.delete_pending != 0 {
        return Err(UNSAFE.into());
    }
    let meta = file.metadata().map_err(|_| MISSING)?;
    Ok(Identity {
        volume: id.volume,
        file_id: u128::from_le_bytes(id.file_id),
        changed: basic.change.into(),
        modified: meta.modified().map_err(|_| MISSING)?,
        length: meta.len(),
    })
}

#[cfg(windows)]
fn open_default(path: &Path) -> Result<(), String> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::null};
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, mode: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            operation: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }
    let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: COM is initialized on this caller's worker thread and paired with uninitialize;
    // ShellExecuteW receives an owned, NUL-terminated filename and no caller-controlled arguments.
    let result = unsafe {
        if CoInitializeEx(null(), 2 | 4) < 0 {
            return Err(OPEN_FAILED.into());
        }
        let result = ShellExecuteW(
            std::ptr::null_mut(),
            null(),
            file.as_ptr(),
            null(),
            null(),
            1,
        );
        CoUninitialize();
        result
    };
    if result > 32 {
        Ok(())
    } else {
        Err(OPEN_FAILED.into())
    }
}

#[cfg(target_os = "linux")]
fn open_default(path: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let executable = [
        "/usr/bin/xdg-open",
        "/bin/xdg-open",
        "/run/current-system/sw/bin/xdg-open",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.is_file())
    .ok_or("No está disponible xdg-open.")?;
    // A canonical absolute path is never an option, and is passed as a single non-shell argument.
    // Keep child output away from the TUI. This may wait, so only call on the open worker.
    let status = Command::new(executable)
        .arg(path)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| OPEN_FAILED)?;
    if status.success() {
        Ok(())
    } else {
        Err(OPEN_FAILED.into())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn open_for_identity(_: &Path, _: bool) -> Result<File, String> {
    Err(OPEN_FAILED.into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn opened_path(_: &File) -> Result<PathBuf, String> {
    Err(OPEN_FAILED.into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn file_identity(_: &File) -> Result<Identity, String> {
    Err(OPEN_FAILED.into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn open_default(_: &Path) -> Result<(), String> {
    Err(OPEN_FAILED.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, fs};

    struct Workspace(PathBuf);

    impl Workspace {
        fn new() -> Self {
            use crate::aether::workspace::root_is_acceptable;
            let base = std::env::temp_dir();
            let suffix = format!("aether-live-doc-{}", uuid::Uuid::new_v4());
            let mut path = base.join(&suffix);
            if root_is_acceptable(&path.to_string_lossy()).is_err() {
                // Windows's default temporary folder is under AppData, which is intentionally forbidden.
                path = PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(suffix);
            }
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.path(name);
            fs::write(&path, b"review me").unwrap();
            path
        }

        fn roots(&self) -> [String; 1] {
            [self.0.to_str().unwrap().to_owned()]
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn eligible_documents_are_bound_without_opening_them() {
        let root = Workspace::new();
        for ext in ["html", "md", "pdf", "pptx", "docx", "png", "jpg", "JPEG"] {
            let file = root.file(&format!("Revisión & notas.{ext}"));
            let path = file.to_str().unwrap();
            assert_eq!(validate(path, &root.roots()).unwrap(), file);
            let binding = bind(path, &root.roots()).unwrap();
            binding.revalidate(&root.roots()).unwrap();
            let calls = RefCell::new(Vec::new());
            binding
                .open_with(&root.roots(), |path| {
                    calls.borrow_mut().push(path.to_path_buf());
                    Ok(())
                })
                .unwrap();
            assert_eq!(calls.into_inner(), vec![file]);
        }
    }

    #[test]
    fn missing_nonregular_outside_disallowed_and_credential_paths_are_refused() {
        let root = Workspace::new();
        let outside = Workspace::new();
        let outside_file = outside.file("outside.md");
        let dir = root.path("folder.pdf");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(root.path(".ssh")).unwrap();
        for path in [
            root.path("missing.html"),
            dir,
            outside_file,
            root.file("preview.svg"),
            root.file("file.pdf.exe"),
            root.file("credentials.md"),
            root.file(".env.md"),
            root.file(".ssh/settings.md"),
        ] {
            assert!(
                bind(path.to_str().unwrap(), &root.roots()).is_err(),
                "{path:?}"
            );
        }
        let file = root.file("report.md");
        assert!(bind(file.to_str().unwrap(), &[]).is_err());
        assert!(bind("report.md", &root.roots()).is_err());
    }

    #[test]
    fn nonlocal_devices_streams_and_alias_syntax_are_refused() {
        let root = Workspace::new();
        for candidate in [
            r"\\server\share\report.md".into(),
            "//server/share/report.md".into(),
            "file:///tmp/report.md".into(),
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\report.md".into(),
            r"\\.\C:\report.md".into(),
            format!("{}:stream.md", root.file("report.md").display()),
            root.path("NUL.md").to_string_lossy().into_owned(),
            root.path("COM¹.md").to_string_lossy().into_owned(),
            root.path("LPT9/final.md").to_string_lossy().into_owned(),
            root.path("REPORT~1.MD").to_string_lossy().into_owned(),
            root.path("a/../report.md").to_string_lossy().into_owned(),
        ] {
            assert!(bind(&candidate, &root.roots()).is_err(), "{candidate:?}");
        }
    }

    #[test]
    fn different_bytes_are_refused_even_if_the_filesystem_reports_the_same_revision() {
        let root = Workspace::new();
        let path = root.file("slide.pdf");
        let mut proposal = bind(path.to_str().unwrap(), &root.roots()).unwrap();
        fs::write(&path, b"other PDF").unwrap();
        // Model the timestamp collision observed in a native Windows run, independently
        // of the actual clock resolution on the machine running this regression.
        proposal.identity = file_identity(&proposal.original).unwrap();
        assert_eq!(proposal.revalidate(&root.roots()).unwrap_err(), CHANGED);
    }

    #[test]
    fn editing_approved_bytes_in_place_requires_a_new_document_proposal() {
        let root = Workspace::new();
        let path = root.file("report.md");
        let binding = bind(path.to_str().unwrap(), &root.roots()).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        // An editor may preserve both byte length and modification time.
        fs::write(&path, b"revised!!").unwrap();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(binding.revalidate(&root.roots()).unwrap_err(), CHANGED);
        assert_eq!(
            binding
                .open_with(&root.roots(), |_| panic!("stale approval"))
                .unwrap_err(),
            CHANGED
        );
        bind(path.to_str().unwrap(), &root.roots())
            .unwrap()
            .open_with(&root.roots(), |_| Ok(()))
            .unwrap();
    }

    #[test]
    fn approval_and_explicit_open_reject_replaced_files_and_dropped_roots() {
        let root = Workspace::new();
        let file = root.file("report.docx");
        let path = file.to_str().unwrap();
        let binding = bind(path, &root.roots()).unwrap();
        let opener = |_: &Path| panic!("unapproved file must not reach the opener");
        assert!(binding.revalidate(&[]).is_err());
        assert!(binding.open_with(&[], opener).is_err());
        fs::rename(&file, root.path("old.docx")).unwrap();
        root.file("report.docx");
        assert!(validate(path, &root.roots()).is_ok());
        assert!(binding.revalidate(&root.roots()).is_err());
        assert!(binding.open_with(&root.roots(), opener).is_err());
    }

    #[test]
    fn rejects_hardlinks_and_linked_ancestors() {
        let root = Workspace::new();
        let outside = Workspace::new();
        let original = outside.file("report.md");
        let alias = root.path("alias.md");
        fs::hard_link(&original, &alias).unwrap();
        assert!(bind(alias.to_str().unwrap(), &root.roots()).is_err());

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside.0, root.path("link")).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.path("link"))
            .arg(&outside.0)
            .status()
            .unwrap()
            .success());
        let linked = root.path("link/report.md");
        assert!(bind(linked.to_str().unwrap(), &root.roots()).is_err());
    }
}
