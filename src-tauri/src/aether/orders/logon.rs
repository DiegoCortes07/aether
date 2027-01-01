//! Has the orders go on after the PC restarts: one entry among the programs that start with the user's session, where they
//! can see it and turn it off. It is there only while an order goes on without them.
use std::path::{Path, PathBuf};

const NAME: &str = if cfg!(windows) { "Aether encargos.lnk" } else { "aether-encargos.desktop" };

/// Where the session looks for what starts with it. `None` where that was never proven: there the orders go on when Aether
/// is opened.
fn folder() -> Option<PathBuf> {
    // A test never touches the one of whoever runs it.
    if cfg!(test) { return None; }
    #[cfg(windows)]
    return crate::platform_paths::windows::startup();
    #[cfg(target_os = "linux")]
    return std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"))).map(|config| config.join("autostart"));
    #[cfg(not(any(windows, target_os = "linux")))]
    return None;
}

pub(super) fn put(app: &Path) { if let Some(folder) = folder() { let _ = put_in(&folder, app); } }

pub(super) fn take_away() { if let Some(folder) = folder() { take_from(&folder); } }

fn put_in(folder: &Path, app: &Path) -> std::io::Result<()> {
    let (path, entry) = (folder.join(NAME), entry(app).ok_or(std::io::ErrorKind::InvalidInput)?);
    if std::fs::read(&path).is_ok_and(|old| old == entry) { return Ok(()); }
    std::fs::create_dir_all(folder)?;
    std::fs::write(path, entry)
}

fn take_from(folder: &Path) { let _ = std::fs::remove_file(folder.join(NAME)); }

fn entry(app: &Path) -> Option<Vec<u8>> {
    let app = app.to_str()?;
    if cfg!(windows) { shortcut(app, super::worker::FLAG) } else { desktop(app, super::worker::FLAG).map(String::into_bytes) }
}

/// A Windows shortcut (MS-SHLLINK) that opens `target` minimized. The target goes in its environment block alone, which the
/// shell reads as it is.
fn shortcut(target: &str, args: &str) -> Option<Vec<u8>> {
    /// Characters of the target with its end, as the format fixes them.
    const MOST: usize = 260;
    const WORKING_FOLDER: u32 = 0x10;
    const ARGUMENTS: u32 = 0x20;
    const UNICODE: u32 = 0x80;
    const TARGET_IN_BLOCK: u32 = 0x200;
    const MINIMIZED: u32 = 7;
    let wide: Vec<u16> = target.encode_utf16().collect();
    // In that block `%name%` would be replaced, and a longer one cut.
    if wide.len() >= MOST || target.contains('%') { return None; }
    let folder = target.rsplit_once(['\\', '/'])?.0;
    let mut link = Vec::new();
    let numbers = |values: &[u32], link: &mut Vec<u8>| for value in values { link.extend(value.to_le_bytes()); };
    numbers(&[0x4C, 0x0002_1401, 0, 0xC0, 0x4600_0000, WORKING_FOLDER | ARGUMENTS | UNICODE | TARGET_IN_BLOCK, 0x20], &mut link);
    numbers(&[0; 8], &mut link);
    numbers(&[MINIMIZED, 0, 0, 0], &mut link);
    for text in [folder, args] {
        let text: Vec<u16> = text.encode_utf16().collect();
        link.extend((text.len() as u16).to_le_bytes());
        link.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
    }
    numbers(&[0x314, 0xA000_0001], &mut link);
    let mut narrow: Vec<u8> = target.chars().map(|letter| if letter.is_ascii() { letter as u8 } else { b'?' }).collect();
    narrow.resize(MOST, 0);
    link.extend(narrow);
    link.extend(wide.iter().copied().chain(std::iter::repeat(0)).take(MOST).flat_map(u16::to_le_bytes));
    numbers(&[0], &mut link);
    Some(link)
}

/// An entry of the freedesktop autostart folder.
fn desktop(target: &str, args: &str) -> Option<String> {
    // These would need two levels of escapes, and no install has them.
    if target.contains(|letter: char| letter.is_control() || "\"`$\\%".contains(letter)) { return None; }
    Some(format!("[Desktop Entry]\nType=Application\nName=Aether encargos\nExec=\"{target}\" {args}\nTerminal=false\nNoDisplay=true\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder { fn new() -> Self { Self(std::env::temp_dir().join(format!("aether-logon-{}", uuid::Uuid::new_v4()))) } }
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn app() -> &'static Path { Path::new(if cfg!(windows) { "C:\\Aether ñandú\\aether-tui.exe" } else { "/opt/aether ñandú/aether-tui" }) }

    #[test]
    fn it_is_put_once_follows_the_program_and_goes_away() {
        let starts = Folder::new();
        put_in(&starts.0, app()).unwrap();
        let file = starts.0.join(NAME);
        let first = std::fs::read(&file).unwrap();
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        put_in(&starts.0, app()).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), written, "the same one is not written again");
        put_in(&starts.0, &app().with_file_name("otro")).unwrap();
        assert_ne!(std::fs::read(&file).unwrap(), first);
        take_from(&starts.0);
        assert!(!file.exists());
        take_from(&starts.0);
        assert!(folder().is_none(), "a test never reaches the real one");
    }

    /// The layout that Windows 11 was seen to open, by `Start-Process` and by the shell's own `open`.
    #[test]
    fn a_shortcut_says_what_to_open_how_and_from_where() {
        let target = "C:\\Aether ñandú\\aether-tui.exe";
        let link = shortcut(target, "--orders").unwrap();
        let number = |at: usize| u32::from_le_bytes(link[at..at + 4].try_into().unwrap());
        let text = |at: usize, units: usize| String::from_utf16(&link[at..at + 2 * units].chunks(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect::<Vec<_>>()).unwrap();
        assert_eq!((number(0), number(20), number(60)), (0x4C, 0x2B0, 7));
        assert_eq!(link[4..20], [1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let folder = "C:\\Aether ñandú".encode_utf16().count();
        assert_eq!((link[76] as usize, text(78, folder).as_str()), (folder, "C:\\Aether ñandú"));
        let args = 78 + 2 * folder;
        assert_eq!((link[args], text(args + 2, 8).as_str()), (8, "--orders"));
        let block = args + 2 + 16;
        assert_eq!((number(block), number(block + 4)), (0x314, 0xA000_0001));
        assert!(link[block + 8..].starts_with(b"C:\\Aether ?and?\\aether-tui.exe\0"));
        assert_eq!(text(block + 268, target.encode_utf16().count() + 1), format!("{target}\0"));
        assert_eq!((link.len(), number(link.len() - 4)), (block + 0x314 + 4, 0));
        assert!(shortcut(&format!("C:\\{}\\a.exe", "x".repeat(260)), "--orders").is_none());
        assert!(shortcut("C:\\%USERNAME%\\a.exe", "--orders").is_none());
    }

    #[test]
    fn a_desktop_entry_keeps_a_path_with_spaces_in_one_piece() {
        assert!(desktop("/opt/mi aether/aether-tui", "--orders").unwrap().contains("\nExec=\"/opt/mi aether/aether-tui\" --orders\n"));
        for odd in ["/opt/a$b", "/opt/a\"b", "/opt/a\nb", "/opt/100%"] { assert!(desktop(odd, "--orders").is_none(), "{odd}"); }
    }
}
