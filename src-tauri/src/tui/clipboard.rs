//! The system clipboard for the terminal's own copy and paste (tui-five-adjustments S5). The TUI captures the mouse (clicks
//! and the wheel are its own), so the host's drag-to-select cannot reach the screen; the TUI selects and copies itself
//! (`selection.rs`) and pastes from here on Ctrl+V or a right click.
//!
//! Windows: the Win32 clipboard as `CF_UNICODETEXT`, declared by hand like `terminal/win.rs` (no extra dependency), and a
//! copied image as `CF_DIBV5` or `CF_DIB` (terminal-manager S3): `save_image` turns it into a PNG (`dib`) saved as a new
//! file in the `pastes` folder of the app's data root, whose path the input then holds as an `[Image #N]` chip.
//! Unix (linux-port S16, `unix`): the tools of the desktop session, `wl-copy` / `wl-paste` on Wayland or `xclip` / `xsel` on X11,
//! found on `PATH`; an image is a PNG the tool prints. With no tool a copy asks the terminal to do it with an OSC 52 sequence
//! (`osc52`, bounded by `OSC52_LIMIT`, terminal-manager S4), as it does when a tool fails; reading then fails with
//! `Unsupported`, so a paste there is the terminal's own (its paste shortcut types the text, which the loop reads as one
//! paste). The tests use an in-memory clipboard per test
//! thread, so they never touch the user's, and a data root they choose.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

// Unix tools print a PNG, so outside the tests only the size limits of `dib` are used there.
#[cfg_attr(all(unix, not(test)), allow(dead_code))]
mod dib;
#[cfg(unix)]
mod unix;
#[cfg(test)]
mod tests;

/// What a paste says when the clipboard cannot be read.
pub(super) const READ_FAILED: &str = "No se pudo leer el portapapeles.";
/// The folder of the data root that keeps pasted images.
pub(super) const PASTES: &str = "pastes";
/// Names tried for one pasted image before giving up: `paste-<stamp>-1.png`, `-2`...
const NAMES: usize = 1000;

/// Why an image on the clipboard was not pasted; `sentence` is what the chat's note says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImageError {
    /// The clipboard did not answer (never, for the tests' in-memory one).
    #[cfg_attr(test, allow(dead_code))]
    Read,
    /// The image is in a layout `dib` does not read.
    Format,
    /// Larger than `dib::MAX_RAW` bytes of pixels or `dib::MAX_SIDE` pixels on a side.
    TooBig,
    /// The PNG could not be written (no data root, a full disk...).
    Save,
}

impl ImageError {
    pub(super) fn sentence(self) -> &'static str {
        match self {
            ImageError::Read => READ_FAILED,
            ImageError::Format => "La imagen del portapapeles tiene un formato que no se puede pegar.",
            ImageError::TooBig => "La imagen del portapapeles es demasiado grande para pegarla.",
            ImageError::Save => "No se pudo guardar la imagen pegada.",
        }
    }
}

/// Puts `text` on the clipboard, replacing what was there.
pub(super) fn set(text: &str) -> io::Result<()> {
    imp::set(text)
}

/// The clipboard's text, or `None` when it holds no text.
pub(super) fn get() -> io::Result<Option<String>> {
    imp::get()
}

/// Most bytes of text one OSC 52 copy carries (S4): its base64 is then 100 000 bytes, about where terminals stop taking
/// the sequence. A longer copy is refused (`OSC52_TOO_LONG`) rather than cut.
#[cfg(any(test, not(windows)))]
pub(super) const OSC52_LIMIT: usize = 75_000;
/// What a copy over `OSC52_LIMIT` says.
#[cfg(any(test, not(windows)))]
pub(super) const OSC52_TOO_LONG: &str = "El texto es demasiado largo para copiarlo a través de la terminal.";

/// The OSC 52 sequence that asks the terminal to put `text` on the system clipboard: `ESC ] 52 ; c ; <base64> BEL`. An
/// `InvalidInput` error carrying `OSC52_TOO_LONG` above `OSC52_LIMIT` bytes.
#[cfg(any(test, not(windows)))]
pub(super) fn osc52(text: &str) -> io::Result<Vec<u8>> {
    if text.len() > OSC52_LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, OSC52_TOO_LONG));
    }
    Ok([b"\x1b]52;c;".as_slice(), crate::terminal::base64::encode(text.as_bytes()).as_bytes(), b"\x07"].concat())
}

/// The clipboard's image as a packed DIB (`CF_DIBV5` before `CF_DIB`), or `None` when it holds none.
#[cfg(not(all(unix, not(test))))]
fn image() -> Result<Option<Vec<u8>>, ImageError> {
    imp::image()
}

/// The image on the clipboard saved as a new PNG in the `pastes` folder of the data root (created when missing): its
/// absolute path, or `None` when the clipboard holds no image. Nothing is written for an image that is refused.
pub(super) fn save_image() -> Result<Option<PathBuf>, ImageError> {
    let Some(png) = clipboard_png()? else { return Ok(None) };
    let root = imp::data_root().map_err(|_| ImageError::Save)?;
    let path = save_png(&root.join(PASTES), &png, crate::collector::now_ms()).map_err(|_| ImageError::Save)?;
    std::path::absolute(&path).map(Some).map_err(|_| ImageError::Save)
}

/// The image file a paste names (keys rule 14): a paste that is nothing but one absolute path, quoted or not (a file
/// dragged onto the terminal pastes its path), to an existing file named `.png`, `.jpg`, `.jpeg`, `.gif` or `.webp`.
/// `None` for anything else, which pastes as text. Its bytes are checked when it is sent (`aether::images`).
pub(super) fn image_path(paste: &str) -> Option<String> {
    let trimmed = paste.trim();
    let unquoted = ['"', '\''].iter().find_map(|q| trimmed.strip_prefix(*q).and_then(|t| t.strip_suffix(*q))).unwrap_or(trimmed);
    if unquoted.is_empty() || unquoted.contains(['\n', '\r', '"']) { return None; }
    let path = Path::new(unquoted);
    let image = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    (image && path.is_absolute() && path.is_file()).then(|| unquoted.to_owned())
}

/// The clipboard's image as PNG bytes: Unix tools print a PNG already (`unix::png`); Windows converts its DIB.
#[cfg(all(unix, not(test)))]
fn clipboard_png() -> Result<Option<Vec<u8>>, ImageError> {
    imp::png()
}

#[cfg(not(all(unix, not(test))))]
fn clipboard_png() -> Result<Option<Vec<u8>>, ImageError> {
    let Some(dib) = image()? else { return Ok(None) };
    dib::png(&dib).map(Some).map_err(|refused| match refused {
        dib::Refused::Format => ImageError::Format,
        dib::Refused::TooBig => ImageError::TooBig,
    })
}

/// Writes `png` as `paste-<stamp>-<n>.png` in `dir` with the first `n` from 1 whose file does not exist yet, so a paste
/// never replaces an earlier one.
fn save_png(dir: &Path, png: &[u8], stamp: u64) -> io::Result<PathBuf> {
    #[cfg(unix)]
    unix::create_private_dir(dir)?;
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    for n in 1..=NAMES {
        let path = dir.join(format!("paste-{stamp}-{n}.png"));
        #[cfg(unix)]
        let options = unix::private_file();
        #[cfg(not(unix))]
        let options = {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            options
        };
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(png)?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "sin nombre libre"))
}

/// Puts a packed DIB on this test thread's clipboard, next to its text.
#[cfg(test)]
pub(super) fn set_image(dib: Vec<u8>) {
    imp::set_image(dib);
}

/// The data root `save_image` writes under on this test thread; without one it writes nothing.
#[cfg(test)]
pub(super) fn set_pastes_root(root: Option<PathBuf>) {
    imp::set_data_root(root);
}

/// The next `set` on this test thread fails with an error of `kind` carrying `reason` (an OSC 52 refusal is
/// `InvalidInput` with `OSC52_TOO_LONG`); the clipboard keeps what it had.
#[cfg(test)]
pub(super) fn refuse_next_set(kind: io::ErrorKind, reason: &'static str) {
    imp::refuse_next_set(kind, reason);
}

#[cfg(all(windows, not(test)))]
mod imp {
    use super::ImageError;
    use std::ffi::c_void;
    use std::io;
    use std::path::PathBuf;
    use std::thread::sleep;
    use std::time::Duration;

    type HANDLE = *mut c_void;
    type BOOL = i32;
    /// Most bytes of a DIB read off the clipboard: the largest image `dib::MAX_RAW` allows, plus room for a header and a
    /// colour table.
    const MAX_DIB: usize = super::dib::MAX_RAW as usize + 64 * 1024;
    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: HANDLE) -> BOOL;
        fn CloseClipboard() -> BOOL;
        fn EmptyClipboard() -> BOOL;
        fn SetClipboardData(format: u32, memory: HANDLE) -> HANDLE;
        fn GetClipboardData(format: u32) -> HANDLE;
        fn IsClipboardFormatAvailable(format: u32) -> BOOL;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> HANDLE;
        fn GlobalLock(memory: HANDLE) -> *mut c_void;
        fn GlobalUnlock(memory: HANDLE) -> BOOL;
        fn GlobalFree(memory: HANDLE) -> HANDLE;
        fn GlobalSize(memory: HANDLE) -> usize;
    }

    /// The clipboard is open while this lives; another program may hold it a moment, so opening is retried briefly.
    struct Open;

    impl Open {
        fn new() -> io::Result<Self> {
            for _ in 0..10 {
                // SAFETY: a null owner is allowed; the clipboard is closed again by `Drop`.
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Ok(Open);
                }
                sleep(Duration::from_millis(15));
            }
            Err(io::Error::last_os_error())
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: this process opened the clipboard in `Open::new`.
            unsafe { CloseClipboard() };
        }
    }

    pub(super) fn set(text: &str) -> io::Result<()> {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let _open = Open::new()?;
        // SAFETY: the block is allocated, filled within its size and unlocked before it is handed over; on success the
        // system owns it, on failure it is freed here.
        unsafe {
            if EmptyClipboard() == 0 {
                return Err(io::Error::last_os_error());
            }
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if memory.is_null() {
                return Err(io::Error::last_os_error());
            }
            let target = GlobalLock(memory).cast::<u16>();
            if target.is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(memory);
                return Err(error);
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            GlobalUnlock(memory);
            if SetClipboardData(CF_UNICODETEXT, memory).is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(memory);
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn get() -> io::Result<Option<String>> {
        // SAFETY: a format query needs no open clipboard.
        if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 {
            return Ok(None);
        }
        let _open = Open::new()?;
        // SAFETY: the handle belongs to the clipboard and is only read, within its size, while it is locked.
        unsafe {
            let memory = GetClipboardData(CF_UNICODETEXT);
            if memory.is_null() {
                return Ok(None);
            }
            let source = GlobalLock(memory).cast::<u16>();
            if source.is_null() {
                return Err(io::Error::last_os_error());
            }
            let units = GlobalSize(memory) / std::mem::size_of::<u16>();
            let slice = std::slice::from_raw_parts(source, units);
            let end = slice.iter().position(|u| *u == 0).unwrap_or(units);
            let text = String::from_utf16_lossy(&slice[..end]);
            GlobalUnlock(memory);
            Ok(Some(text))
        }
    }

    /// The bytes of the clipboard's DIB, copied out while it is locked; a block larger than `MAX_DIB` is not copied.
    pub(super) fn image() -> Result<Option<Vec<u8>>, ImageError> {
        // SAFETY: a format query needs no open clipboard.
        let Some(format) = [CF_DIBV5, CF_DIB].into_iter().find(|format| unsafe { IsClipboardFormatAvailable(*format) } != 0) else {
            return Ok(None);
        };
        let _open = Open::new().map_err(|_| ImageError::Read)?;
        // SAFETY: the handle belongs to the clipboard (the system converts between the DIB formats on request); its size
        // is checked against the bound before anything is read, and it is only read, within that size, while locked.
        unsafe {
            let memory = GetClipboardData(format);
            if memory.is_null() {
                return Ok(None);
            }
            let size = GlobalSize(memory);
            if size > MAX_DIB {
                return Err(ImageError::TooBig);
            }
            let source = GlobalLock(memory).cast::<u8>();
            if source.is_null() {
                return Err(ImageError::Read);
            }
            let bytes = std::slice::from_raw_parts(source, size).to_vec();
            GlobalUnlock(memory);
            Ok(Some(bytes))
        }
    }

    /// The shared data root, the folder the TUI already joins (`tui::root`).
    pub(super) fn data_root() -> io::Result<PathBuf> {
        super::super::root::data_root().map(|root| root.as_path().to_path_buf())
    }
}

#[cfg(all(unix, not(test)))]
mod imp {
    use super::unix::{self, System};
    use super::ImageError;
    use std::io::{self, Write};
    use std::path::PathBuf;

    /// OSC 52 (S4): the terminal puts the text on the system clipboard. Written between two frames, so it never lands
    /// inside one; a terminal without OSC 52 ignores it.
    fn osc52(text: &str) -> io::Result<()> {
        let sequence = super::osc52(text)?;
        let mut out = io::stdout().lock();
        out.write_all(&sequence)?;
        out.flush()
    }

    /// The desktop tool when there is one, OSC 52 when there is none or the tool fails.
    pub(super) fn set(text: &str) -> io::Result<()> {
        unix::set(&unix::detect(), &System::default(), text, osc52)
    }

    /// The tool's text; with no tool `Unsupported`, so the terminal's own paste shortcut types the text instead.
    pub(super) fn get() -> io::Result<Option<String>> {
        unix::get(&unix::detect(), &System::default())
    }

    /// The tool's image as a checked PNG; none for a session without a tool that can print one.
    pub(super) fn png() -> Result<Option<Vec<u8>>, ImageError> {
        unix::png(&unix::detect(), &System::default())
    }

    pub(super) fn data_root() -> io::Result<PathBuf> {
        super::super::root::data_root().map(|root| root.as_path().to_path_buf())
    }
}

#[cfg(test)]
mod imp {
    use super::ImageError;
    use std::cell::RefCell;
    use std::io;
    use std::path::PathBuf;

    thread_local! {
        static CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
        static IMAGE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        static DATA_ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
        static REFUSE: RefCell<Option<(io::ErrorKind, &'static str)>> = const { RefCell::new(None) };
    }

    pub(super) fn refuse_next_set(kind: io::ErrorKind, reason: &'static str) {
        REFUSE.with(|r| *r.borrow_mut() = Some((kind, reason)));
    }

    /// Like `EmptyClipboard`, setting text drops the image.
    pub(super) fn set(text: &str) -> io::Result<()> {
        if let Some((kind, reason)) = REFUSE.with(|r| r.borrow_mut().take()) {
            return Err(io::Error::new(kind, reason));
        }
        CLIPBOARD.with(|c| *c.borrow_mut() = Some(text.to_owned()));
        IMAGE.with(|i| *i.borrow_mut() = None);
        Ok(())
    }

    pub(super) fn get() -> io::Result<Option<String>> {
        Ok(CLIPBOARD.with(|c| c.borrow().clone()))
    }

    pub(super) fn set_image(dib: Vec<u8>) {
        IMAGE.with(|i| *i.borrow_mut() = Some(dib));
    }

    pub(super) fn image() -> Result<Option<Vec<u8>>, ImageError> {
        Ok(IMAGE.with(|i| i.borrow().clone()))
    }

    pub(super) fn set_data_root(root: Option<PathBuf>) {
        DATA_ROOT.with(|r| *r.borrow_mut() = root);
    }

    pub(super) fn data_root() -> io::Result<PathBuf> {
        DATA_ROOT.with(|r| r.borrow().clone()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "sin carpeta de datos"))
    }
}
