//! The system clipboard for the terminal's own copy and paste (tui-five-adjustments S5). The TUI captures the mouse (clicks
//! and the wheel are its own), so the host's drag-to-select cannot reach the screen; the TUI selects and copies itself
//! (`selection.rs`) and pastes from here on Ctrl+V or a right click.
//!
//! Windows: the Win32 clipboard as `CF_UNICODETEXT`, declared by hand like `terminal/win.rs` (no extra dependency).
//! Elsewhere there is no clipboard to reach and both calls fail, so the caller reports it instead of pretending. The
//! tests use an in-memory clipboard per test thread, so they never touch the user's.

use std::io;

/// Puts `text` on the clipboard, replacing what was there.
pub(super) fn set(text: &str) -> io::Result<()> {
    imp::set(text)
}

/// The clipboard's text, or `None` when it holds no text.
pub(super) fn get() -> io::Result<Option<String>> {
    imp::get()
}

#[cfg(all(windows, not(test)))]
mod imp {
    use std::ffi::c_void;
    use std::io;
    use std::thread::sleep;
    use std::time::Duration;

    type HANDLE = *mut c_void;
    type BOOL = i32;
    const CF_UNICODETEXT: u32 = 13;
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
}

#[cfg(all(not(windows), not(test)))]
mod imp {
    use std::io;

    pub(super) fn set(_text: &str) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "sin portapapeles"))
    }

    pub(super) fn get() -> io::Result<Option<String>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "sin portapapeles"))
    }
}

#[cfg(test)]
mod imp {
    use std::cell::RefCell;
    use std::io;

    thread_local! {
        static CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub(super) fn set(text: &str) -> io::Result<()> {
        CLIPBOARD.with(|c| *c.borrow_mut() = Some(text.to_owned()));
        Ok(())
    }

    pub(super) fn get() -> io::Result<Option<String>> {
        Ok(CLIPBOARD.with(|c| c.borrow().clone()))
    }
}
