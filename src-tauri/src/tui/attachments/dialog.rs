//! The Windows file picker of «+ Adjuntar», in a process of its own (`aether-tui --pick-images`): Explorer loads its
//! extensions into whoever opens the dialog, and the dialog moves that process's current folder. The helper shares the
//! console, so the dialog opens over the terminal, and prints the files chosen, one per line.
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

/// The helper mode of the executable (`dispatch_helper`).
pub(crate) const FLAG: &str = "--pick-images";
/// What the chat says when the dialog could not be opened.
pub(crate) const FAILED: &str = "No se pudo abrir el selector de archivos: arrastra la imagen hasta aquí o usa /adjuntar <ruta>.";

/// A dialog that is open; dropping it closes the dialog.
pub(crate) struct Picking { answer: Receiver<Result<Vec<String>, ()>>, stop: Arc<AtomicBool> }

impl Picking {
    pub(crate) fn open() -> Self {
        let (tell, answer) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let open = opener();
        let closing = stop.clone();
        let run = move || { let _ = tell.send(open(&closing)); };
        // A test's dialog has already answered: there is nothing to wait for.
        if cfg!(test) { run(); } else { std::thread::spawn(run); }
        Self { answer, stop }
    }

    /// The files chosen (none when it was cancelled) once the dialog closes; an error when it never opened.
    pub(crate) fn poll(&self) -> Option<Result<Vec<String>, ()>> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(())),
        }
    }
}

impl Drop for Picking {
    fn drop(&mut self) { self.stop.store(true, std::sync::atomic::Ordering::SeqCst); }
}

type Opener = Box<dyn FnOnce(&AtomicBool) -> Result<Vec<String>, ()> + Send>;

#[cfg(test)]
thread_local! { static CHOSEN: std::cell::RefCell<Option<Result<Vec<String>, ()>>> = const { std::cell::RefCell::new(None) }; }

/// What the next dialog of this test thread answers; a test never opens a real one.
#[cfg(test)]
pub(crate) fn choose(files: Result<Vec<String>, ()>) { CHOSEN.with(|chosen| *chosen.borrow_mut() = Some(files)); }

#[cfg(test)]
fn opener() -> Opener {
    let files = CHOSEN.with(|chosen| chosen.borrow_mut().take()).unwrap_or(Err(()));
    Box::new(move |_| files)
}

#[cfg(all(windows, not(test)))]
fn opener() -> Opener {
    Box::new(|stop| {
        use std::io::Read;
        use std::process::{Command, Stdio};
        let mut child = std::env::current_exe().and_then(|exe| Command::new(exe).arg(FLAG).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()).map_err(|_| ())?;
        let status = loop {
            if stop.load(std::sync::atomic::Ordering::SeqCst) { let _ = child.kill(); }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(_) => return Err(()),
            }
        };
        let mut out = String::new();
        child.stdout.take().ok_or(())?.take(64 * 1024).read_to_string(&mut out).map_err(|_| ())?;
        if status.success() { Ok(out.lines().map(str::to_owned).collect()) } else { Err(()) }
    })
}

#[cfg(all(not(windows), not(test)))]
fn opener() -> Opener { Box::new(|_| Err(())) }

/// The most files the helper hands over: past what a message takes, so the chat says that there are too many, and well
/// under what a pipe holds, so it never waits for a reader.
#[cfg(windows)]
const HANDED: usize = 4 * crate::aether::images::MAX_IMAGES;

/// The files of the dialog's answer: one whole path, or the folder and then each name.
#[cfg(windows)]
fn chosen(answer: &[u16]) -> Vec<String> {
    let mut parts = answer.split(|unit| *unit == 0).take_while(|part| !part.is_empty()).map(String::from_utf16_lossy);
    let Some(first) = parts.next() else { return Vec::new() };
    let names: Vec<String> = parts.collect();
    if names.is_empty() { return vec![first]; }
    names.iter().take(HANDED).map(|name| std::path::Path::new(&first).join(name).to_string_lossy().into_owned()).collect()
}

/// Entry of `aether-tui --pick-images`: 0 with the files chosen on stdout (none when cancelled), 1 when it could not open.
#[cfg(windows)]
pub(crate) fn main() -> i32 {
    match win::open() {
        Some(answer) => {
            for file in chosen(&answer) { println!("{file}"); }
            0
        }
        None => 1,
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    /// `OPENFILENAMEW`, declared by hand as the clipboard is.
    #[repr(C)]
    pub(super) struct OpenFileName {
        size: u32, owner: *mut c_void, instance: *mut c_void, filter: *const u16, custom_filter: *mut u16, custom_len: u32,
        filter_index: u32, file: *mut u16, file_len: u32, title_out: *mut u16, title_len: u32, folder: *const u16,
        title: *const u16, flags: u32, file_offset: u16, extension_offset: u16, extension: *const u16, data: isize,
        hook: *mut c_void, template: *const u16, reserved: *mut c_void, reserved_len: u32, flags_ex: u32,
    }

    /// Explorer's dialog, several files, only ones that exist, without «read only» and without touching the recent list.
    const FLAGS: u32 = 0x0008_0000 | 0x200 | 0x1000 | 0x800 | 0x4 | 0x8 | 0x0200_0000;
    const LENGTH: usize = 16 * 1024;

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(request: *mut OpenFileName) -> i32;
        fn CommDlgExtendedError() -> u32;
    }
    #[link(name = "user32")]
    extern "system" { fn SetProcessDpiAwarenessContext(context: isize) -> i32; }
    #[link(name = "kernel32")]
    extern "system" { fn GetConsoleWindow() -> *mut c_void; }

    /// The dialog's answer: empty when it was cancelled, `None` when it could not open.
    pub(super) fn open() -> Option<Vec<u16>> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let filter = wide("Imágenes (PNG, JPEG, GIF, WebP)\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0");
        let title = wide("Adjuntar imágenes al mensaje");
        let mut file = vec![0u16; LENGTH];
        // SAFETY: every pointer is null or to a buffer that outlives the call, with its own length; this process does
        // nothing else, so its awareness of the screen's scale and its COM apartment are the dialog's alone.
        unsafe {
            SetProcessDpiAwarenessContext(-4);
            windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED as u32);
            let mut request = OpenFileName {
                size: std::mem::size_of::<OpenFileName>() as u32, filter: filter.as_ptr(), filter_index: 1,
                file: file.as_mut_ptr(), file_len: LENGTH as u32, title: title.as_ptr(), flags: FLAGS,
                // Windows Terminal makes this window its own, so the dialog stays over the terminal.
                owner: GetConsoleWindow(), ..std::mem::zeroed()
            };
            if GetOpenFileNameW(&mut request) != 0 { return Some(file); }
            (CommDlgExtendedError() == 0).then(Vec::new)
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn the_answer_is_one_path_or_a_folder_and_its_names() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        assert!(super::chosen(&wide("\0\0")).is_empty() && super::chosen(&[]).is_empty());
        assert_eq!(super::chosen(&wide("C:\\fotos\\a b.png\0\0\0")), ["C:\\fotos\\a b.png"]);
        assert_eq!(super::chosen(&wide("C:\\fotos\0a.png\0ñ.jpg\0\0resto")), ["C:\\fotos\\a.png", "C:\\fotos\\ñ.jpg"]);
        // A whole folder of pictures: more than a message takes, but not all of them.
        let many = format!("C:\\fotos\0{}\0", (0..900).map(|n| format!("{n}.png\0")).collect::<String>());
        assert_eq!(super::chosen(&wide(&many)).len(), super::HANDED);
        assert_eq!(std::mem::size_of::<super::win::OpenFileName>(), if cfg!(target_pointer_width = "64") { 152 } else { 88 });
    }
}
