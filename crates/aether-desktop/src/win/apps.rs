//! Windows and applications: which are open, which has the keyboard, and how to start or bring one forward.
//!
//! What the user or the model calls something is only ever compared with names that Windows gave us. It is never handed to the
//! shell, so a path, an address or a command line can at most fail to be found. Dedicated consoles use fixed profiles instead.
mod console;
pub(crate) use console::{Console, Shell};
use super::element::{plain, Apartment, Com};
use crate::{Monitor, Point, Rect, Window};
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::core::{GUID, PWSTR};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, HWND, LPARAM, POINT, PROPERTYKEY, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY};
use windows_sys::Win32::System::Com::{CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows_sys::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_SESSIONSTATE_LOCK};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_READOBJECTS, HDESK, UOI_NAME};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_MENU,
};
use windows_sys::Win32::UI::Shell::{
    AssocQueryStringW, BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    SHGetKnownFolderPath, ShellExecuteExW, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetAncestor, GetClassNameW, GetForegroundWindow, GetLastActivePopup, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, WindowFromPoint, GA_ROOT, GA_ROOTOWNER,
    GWL_EXSTYLE, SW_RESTORE, SW_SHOWNORMAL, WINDOWPLACEMENT, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

// ---- What a window is -------------------------------------------------------------------------------------------------------

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }
fn until_nul(text: &[u16]) -> String { String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())]) }

fn class_of(hwnd: HWND) -> String {
    let mut text = [0u16; 256];
    unsafe { GetClassNameW(hwnd, text.as_mut_ptr(), text.len() as i32) };
    until_nul(&text)
}

/// The title Windows keeps for the window: reading it does not wait for the application, hung or not.
fn title_of(hwnd: HWND) -> String {
    let mut text = [0u16; 512];
    unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
    until_nul(&text)
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

/// Store applications live in a window of their own inside a frame that belongs to ApplicationFrameHost, the same process for
/// all of them. While the frame is minimised the inner window is taken out of it, and only the title says whose it is.
fn guest_of(hwnd: HWND) -> Option<u32> {
    if class_of(hwnd) != "ApplicationFrameWindow" { return None; }
    let class = wide("Windows.UI.Core.CoreWindow");
    let mut guest = unsafe { FindWindowExW(hwnd, null_mut(), class.as_ptr(), null()) };
    if guest.is_null() {
        let title = title_of(hwnd);
        if title.is_empty() { return None; }
        guest = unsafe { FindWindowExW(null_mut(), null_mut(), class.as_ptr(), wide(&title).as_ptr()) };
    }
    (!guest.is_null()).then(|| pid_of(guest))
}

fn application_of(hwnd: HWND) -> u32 { guest_of(hwnd).unwrap_or_else(|| pid_of(hwnd)) }

/// The level of rights Windows compares before it lets one process send input to another.
fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 { return None; }
    let token = Handle(token);
    // The label and the longest SID there is take 84 bytes; as u64 because the structure starts with a pointer.
    let mut label = [0u64; 16];
    let mut size = 0;
    unsafe {
        if GetTokenInformation(token.0, TokenIntegrityLevel, label.as_mut_ptr().cast(), size_of_val(&label) as u32, &mut size) == 0 { return None; }
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        if sid.is_null() { return None; }
        let count = *GetSidSubAuthorityCount(sid);
        (count > 0).then(|| *GetSidSubAuthority(sid, u32::from(count) - 1))
    }
}

/// The file name of the program, and whether it has more rights than this process. What cannot be known counts as having them.
fn program(pid: u32) -> (String, bool) {
    static OURS: OnceLock<u32> = OnceLock::new();
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() { return (String::new(), true); }
    let process = Handle(process);
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    let known = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut size) } != 0;
    let name = if known { file_name(&until_nul(&path)) } else { String::new() };
    let ours = *OURS.get_or_init(|| integrity(unsafe { GetCurrentProcess() }).unwrap_or(0));
    (name, integrity(process.0).is_none_or(|level| level > ours))
}

fn file_name(path: &str) -> String { path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase() }

fn rect(r: RECT) -> Rect { Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom } }

/// What the user sees of the window, without the invisible border Windows adds; for a minimised one, where it will come back to.
fn bounds(hwnd: HWND, minimized: bool) -> Rect {
    let mut seen = RECT::default();
    unsafe {
        if minimized {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut place) != 0 { seen = place.rcNormalPosition; }
        } else if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut seen).cast(), size_of::<RECT>() as u32) < 0 {
            GetWindowRect(hwnd, &mut seen);
        }
    }
    rect(seen)
}

/// The monitor with most of the window, or the nearest one when it is outside all of them.
fn monitor_of(window: Rect, monitors: &[Monitor]) -> u8 {
    let shared = |m: Rect| {
        let width = window.right.min(m.right) - window.left.max(m.left);
        let height = window.bottom.min(m.bottom) - window.top.max(m.top);
        if width > 0 && height > 0 { i64::from(width) * i64::from(height) } else { 0 }
    };
    let away = |m: Rect| {
        let (x, y) = ((window.left + window.right) / 2, (window.top + window.bottom) / 2);
        let far = |at: i32, from: i32, to: i32| i64::from((from - at).max(at - to).max(0));
        far(x, m.left, m.right) + far(y, m.top, m.bottom)
    };
    monitors.iter().max_by_key(|m| (shared(m.rect), -away(m.rect))).map_or(0, |m| m.index)
}

fn describe(hwnd: HWND, monitors: &[Monitor]) -> Window {
    let minimized = unsafe { IsIconic(hwnd) } != 0;
    let pid = application_of(hwnd);
    let (process, elevated) = program(pid);
    let rect = bounds(hwnd, minimized);
    let title = plain(&title_of(hwnd), 300);
    Window { hwnd: hwnd as isize, pid, process, title, class: class_of(hwnd), rect, monitor: monitor_of(rect, monitors), minimized, elevated }
}

/// Menus, drop-down lists and tips are windows without a title. They get the one of the window they came out of, so that the
/// user and the rules can tell where a click would land; everything else is their own.
fn describe_any(hwnd: HWND, monitors: &[Monitor]) -> Window {
    let mut window = describe(hwnd, monitors);
    if window.title.is_empty() {
        let from = unsafe { [GetAncestor(hwnd, GA_ROOTOWNER), GetForegroundWindow()] };
        let title = from.into_iter().filter(|&h| !h.is_null() && h != hwnd && application_of(h) == window.pid).map(title_of).find(|t| !t.is_empty());
        window.title = plain(&title.unwrap_or_default(), 300);
    }
    window
}

// ---- Which are open ---------------------------------------------------------------------------------------------------------

/// Whether Alt+Tab offers it, of the windows that are visible. `alone` is false for a dialog whose owner is offered instead.
fn offered(ex_style: u32, named: bool, alone: bool) -> bool {
    named && (ex_style & WS_EX_APPWINDOW != 0 || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0 && alone)
}

/// The rule Alt+Tab follows: of a window and its dialogs only the first appears, unless the first is an invisible one.
fn alone(hwnd: HWND) -> bool {
    unsafe {
        let first = GetAncestor(hwnd, GA_ROOTOWNER);
        first == hwnd || IsWindowVisible(first) == 0
    }
}

fn in_alt_tab(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 { return false; }
        // Suspended applications and other virtual desktops: visible for the system, not for the user.
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        cloaked == 0 && offered(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32, !title_of(hwnd).trim().is_empty() || guest_of(hwnd).is_some(), alone(hwnd))
    }
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> i32 {
    (*(list as *mut Vec<HWND>)).push(hwnd);
    1
}

/// The windows a person would see in Alt+Tab, front to back.
pub fn windows(monitors: &[Monitor]) -> Vec<Window> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect), &raw mut all as LPARAM) };
    all.into_iter().filter(|&hwnd| in_alt_tab(hwnd)).map(|hwnd| describe(hwnd, monitors)).collect()
}

/// The window with the keyboard, by its handle alone: cheap enough to ask between two letters.
pub fn front() -> isize { unsafe { GetForegroundWindow() as isize } }
pub fn process_of(hwnd: isize) -> String { program(application_of(hwnd as HWND)).0 }

pub fn foreground(monitors: &[Monitor]) -> Option<Window> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_null()).then(|| describe_any(hwnd, monitors))
}

/// The top-level window that would receive a click at `at`.
pub fn under(at: Point, monitors: &[Monitor]) -> Option<Window> {
    let hwnd = unsafe { GetAncestor(WindowFromPoint(POINT { x: at.x, y: at.y }), GA_ROOT) };
    (!hwnd.is_null()).then(|| describe_any(hwnd, monitors))
}

// ---- What the user calls it -------------------------------------------------------------------------------------------------

/// An application that is called by names its program does not have. Names are written as `fold` leaves them, the usual first.
struct App { names: &'static [&'static str], processes: &'static [&'static str] }

const APPS: &[App] = &[
    App { names: &["google chrome", "chrome"], processes: &["chrome.exe"] },
    App { names: &["microsoft edge", "edge"], processes: &["msedge.exe"] },
    App { names: &["firefox", "mozilla firefox"], processes: &["firefox.exe"] },
    App { names: &["brave", "brave browser"], processes: &["brave.exe"] },
    App { names: &["opera", "opera browser", "opera gx", "navegador opera"], processes: &["opera.exe"] },
    App { names: &["vivaldi"], processes: &["vivaldi.exe"] },
    App { names: &["explorador de archivos", "file explorer", "explorador", "explorador de windows", "windows explorer", "explorer"], processes: &["explorer.exe"] },
    App { names: &["bloc de notas", "notepad"], processes: &["notepad.exe"] },
    App { names: &["calculadora", "calculator", "calc"], processes: &["calculatorapp.exe", "calculator.exe", "calc.exe"] },
    App { names: &["configuracion", "settings", "ajustes", "configuracion de windows", "windows settings"], processes: &["systemsettings.exe"] },
    App { names: &["visual studio code", "vs code", "vscode", "code"], processes: &["code.exe"] },
    App { names: &["word", "microsoft word"], processes: &["winword.exe"] },
    App { names: &["excel", "microsoft excel"], processes: &["excel.exe"] },
    App { names: &["powerpoint", "microsoft powerpoint", "power point"], processes: &["powerpnt.exe"] },
    App { names: &["outlook", "microsoft outlook"], processes: &["olk.exe", "outlook.exe"] },
    App { names: &["microsoft teams", "teams"], processes: &["ms-teams.exe", "teams.exe"] },
    App { names: &["whatsapp", "whats app", "wasap", "guasap"], processes: &["whatsapp.root.exe", "whatsapp.exe"] },
    App { names: &["paint", "mspaint"], processes: &["mspaint.exe"] },
    App { names: &["fotos", "photos", "microsoft photos"], processes: &["photos.exe", "microsoft.photos.exe"] },
    App { names: &["herramienta recortes", "snipping tool", "recortes"], processes: &["snippingtool.exe"] },
    App { names: &["reproductor multimedia", "media player"], processes: &["microsoft.media.player.exe"] },
    App { names: &["microsoft store", "tienda de microsoft", "tienda", "store"], processes: &["winstore.app.exe"] },
    App { names: &["administrador de tareas", "task manager"], processes: &["taskmgr.exe"] },
    App { names: &["panel de control", "control panel"], processes: &[] },
    // These are here to be recognised and turned away: the names of Store packages say nothing of the program they start.
    App { names: &["terminal", "windows terminal"], processes: &["windowsterminal.exe"] },
    App { names: &["windows powershell", "powershell"], processes: &["powershell.exe"] },
    App { names: &["simbolo del sistema", "command prompt", "cmd"], processes: &["cmd.exe"] },
    App { names: &["git bash", "bash"], processes: &["bash.exe"] },
    App { names: &["wsl", "ubuntu", "debian", "kali linux"], processes: &["wsl.exe"] },
    App { names: &["editor del registro", "registry editor", "regedit"], processes: &["regedit.exe"] },
    App { names: &["1password"], processes: &["1password.exe"] },
    App { names: &["bitwarden"], processes: &["bitwarden.exe"] },
    App { names: &["keepass", "keepassxc"], processes: &["keepass.exe", "keepassxc.exe"] },
];

const BROWSERS: [&str; 6] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe"];
/// Whichever browser the user chose for Windows.
const ANY_BROWSER: [&str; 5] = ["navegador", "navegador web", "browser", "web browser", "internet"];
const FILLER: [&str; 21] = [
    "el", "la", "los", "las", "un", "una", "de", "del", "en", "con", "mi", "the", "of", "in", "with", "my", "app", "aplicacion", "programa", "ventana", "window",
];

/// Lower case, without accents, and with a space for every sign but `+`: how two names are compared.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            // An accent can also come as a character of its own, after the letter.
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        if c.is_alphanumeric() || c == '+' { out.push(c); } else if !out.is_empty() && !out.ends_with(' ') { out.push(' '); }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Without the words around the name: «la ventana de Word» is Word.
fn bare(folded: &str) -> &str {
    let mut rest = folded;
    while let Some((_, tail)) = rest.split_once(' ').filter(|(word, _)| FILLER.contains(word)) { rest = tail; }
    while let Some((head, _)) = rest.rsplit_once(' ').filter(|(_, word)| FILLER.contains(word)) { rest = head; }
    rest
}

fn called(name: &str) -> Option<&'static App> { APPS.iter().find(|app| app.names.contains(&name)) }
fn running_as(process: &str) -> Option<&'static App> { APPS.iter().find(|app| app.processes.contains(&process)) }
fn stem(process: &str) -> String { fold(process.strip_suffix(".exe").unwrap_or(process)) }
fn has_words(text: &str, words: &str) -> bool { format!(" {text} ").contains(&format!(" {words} ")) }
fn letters(text: &str) -> f32 { text.chars().filter(|c| *c != ' ').count() as f32 }

/// One letter too many, too few, changed, or two of them swapped.
fn one_slip(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    a.len() <= 1 && b.len() <= 1 || a.len() == 2 && b.len() == 2 && a[0] == b[1] && a[1] == b[0]
}

/// How much of what was asked is among `words`, by letters, from 0 to 1. A beginning or a slip counts for a little less; in a
/// short word a slip is another word.
fn found(asked: &str, words: &[&str]) -> f32 {
    let close = |a: &str, b: &str| {
        let (len_a, len_b) = (letters(a), letters(b));
        if a == b { 1.0 } else if len_a >= 4.0 && b.starts_with(a) || len_a.min(len_b) >= 6.0 && one_slip(a, b) { 0.85 } else { 0.0 }
    };
    let (mut all, mut got) = (0.0, 0.0);
    for word in asked.split(' ').filter(|word| !FILLER.contains(word)) {
        all += letters(word);
        got += letters(word) * words.iter().map(|other| close(word, other)).fold(0.0, f32::max);
    }
    if all > 0.0 { got / all } else { 0.0 }
}

/// The part of a title where the application writes its own name, the last one; in a browser, the site, which is the one before.
fn signature(title: &str, browser: bool) -> Option<String> {
    let title = title.replace(['—', '–', '|', '·'], "-");
    let (rest, last) = title.rsplit_once(" - ")?;
    if !browser { return Some(fold(last)); }
    let site = rest.rsplit_once(" - ").map_or(rest, |(_, site)| site).trim();
    // «(3) WhatsApp», and «Outlook y 2 páginas más» in Edge.
    let site = fold(site.strip_prefix('(').and_then(|s| s.split_once(") ")).map_or(site, |(_, site)| site));
    let words: Vec<&str> = site.split(' ').collect();
    match words.as_slice() {
        [site @ .., "y", _, "pagina" | "paginas", "mas"] | [site @ .., "and", _, "more", "page" | "pages"] => Some(site.join(" ")),
        _ => Some(site),
    }
}

/// From here on the window is what was asked for, and not only something that mentions it.
const IS: u8 = 90;
/// Below this nothing is brought forward: no window is better than the wrong one.
const ENOUGH: u8 = 60;

fn fit(asked: &str, window: &Window, browser: &str) -> u8 {
    if asked.is_empty() { return 0; }
    let title = fold(&window.title);
    if asked == title { return 100; }
    let process = window.process.as_str();
    let browses = BROWSERS.contains(&process);
    if ANY_BROWSER.contains(&asked) { return if process == browser && !browser.is_empty() { 95 } else if browses { IS } else { 0 }; }
    let (stem, app, called) = (stem(process), running_as(process), called(asked));
    // The list of windows shows the program with its «.exe», and a model asks for what it read.
    if asked == stem || asked == fold(process) || called.is_some_and(|c| c.processes.contains(&process)) { return 95; }
    let signature = signature(&window.title, browses).unwrap_or_default();
    if asked == signature { return IS; }
    // Asking for an application by its name is not asking for a page that talks about it.
    if called.is_some() { return 0; }
    let mut words: Vec<&str> = stem.split(' ').chain(app.iter().flat_map(|a| a.names).flat_map(|name| name.split(' '))).collect();
    if !browses && found(asked, &words.iter().copied().chain(signature.split(' ')).collect::<Vec<_>>()) >= 1.0 { return IS; }
    words.extend(title.split(' '));
    // «informe en word» is not the report that is open in the browser.
    let elsewhere = APPS.iter().any(|a| !a.processes.contains(&process) && a.names.iter().any(|name| has_words(asked, name) && !has_words(&title, name)));
    (found(asked, &words) * if elsewhere { 40.0 } else { 85.0 }) as u8
}

fn best<'a>(name: &str, windows: &'a [Window], least: u8, browser: &str) -> Option<&'a Window> {
    let name = fold(name);
    let mut best: Option<(u8, &Window)> = None;
    for window in windows {
        let score = fit(&name, window, browser).max(fit(bare(&name), window, browser));
        // Between equals, the one in front.
        if score >= least && best.is_none_or(|(top, _)| score > top) { best = Some((score, window)); }
    }
    best.map(|(_, window)| window)
}

/// The best match for what the user or the model called it, among `windows`.
pub fn find<'a>(name: &str, windows: &'a [Window]) -> Option<&'a Window> { best(name, windows, ENOUGH, &browser_for(name)) }

/// A window of the application called `name`. `find` also accepts a window by the words of its title, which is right for going to
/// one and wrong for opening an application: a page about Steam is not Steam.
pub fn running<'a>(name: &str, windows: &'a [Window]) -> Option<&'a Window> { best(name, windows, IS, &browser_for(name)) }

/// A translated menu entry may use another name. A random window that appeared in the meantime is not a match.
pub(crate) fn launched<'a>(asked: &str, installed: &str, windows: &'a [Window]) -> Option<&'a Window> {
    running(asked, windows).or_else(|| running(installed, windows))
}

fn browser_for(name: &str) -> String { if ANY_BROWSER.contains(&bare(&fold(name))) { default_browser() } else { String::new() } }

/// The program Windows opens an https address with; empty when it does not say.
fn default_browser() -> String {
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    let hr = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, wide("https").as_ptr(), null(), path.as_mut_ptr(), &mut size) };
    if hr == 0 { file_name(&until_nul(&path)) } else { String::new() }
}

// ---- Bringing one forward ---------------------------------------------------------------------------------------------------

/// The window, or a dialog of it.
fn in_front(hwnd: HWND) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        !front.is_null() && (front == hwnd || GetAncestor(front, GA_ROOTOWNER) == GetAncestor(hwnd, GA_ROOTOWNER))
    }
}

/// Windows only lets the process that received the last input change the window in front. These two make it this one: a tap of
/// the key without a meaning (0xE8), and one of Alt with that key in the middle, which keeps it from opening a menu. A mouse
/// event that moves nothing would do too, but it never reaches the hooks, and `hook` takes input it did not see for the
/// user's hand.
fn earn_the_front(alt: bool) {
    let tag = super::input::tag();
    let key = |vk, flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: tag } } };
    // In a single call nothing can get in between, so the Alt cannot stay down.
    let tap = [key(VK_MENU, 0), key(0xE8, 0), key(0xE8, KEYEVENTF_KEYUP), key(VK_MENU, KEYEVENTF_KEYUP)];
    let events: &[INPUT] = if alt { &tap } else { &tap[1..3] };
    unsafe { SendInput(events.len() as u32, events.as_ptr(), size_of::<INPUT>() as i32) };
}

/// Brings it forward and checks that it is.
pub fn focus(hwnd: isize) -> Result<(), String> {
    let hwnd = hwnd as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 { return Err("Esa ventana ya no está abierta.".into()); }
        if IsIconic(hwnd) != 0 { ShowWindowAsync(hwnd, SW_RESTORE); } else if in_front(hwnd) { return Ok(()); }
        // With a dialog open the window itself takes no input.
        let dialog = GetLastActivePopup(hwnd);
        let target = if !dialog.is_null() && IsWindowVisible(dialog) != 0 { dialog } else { hwnd };
        for step in 0..3 {
            if step > 0 { earn_the_front(step == 2); }
            // A refusal is known at once; a change that was accepted takes a moment to be seen.
            let limit = Duration::from_millis(if SetForegroundWindow(target) != 0 || step == 2 { 100 } else { 0 });
            let asked = Instant::now();
            loop {
                if in_front(hwnd) { return Ok(()); }
                if asked.elapsed() >= limit { break; }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    Err("Windows no permitió traer esa ventana al frente.".into())
}

// ---- Starting one -----------------------------------------------------------------------------------------------------------

/// An application of the Start menu. `id` is what Windows starts it by, `shell:AppsFolder\…` or the path of its shortcut, and
/// `target` the program it leads to; empty for Store applications, which are not started by a file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry { name: String, id: String, target: String }

const APPS_FOLDER: &str = "shell:AppsFolder\\";

const IID_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const IID_ITEM2: GUID = GUID::from_u128(0x7e9fb0d3_919f_4307_ab2e_9b1860310c93);
const IID_ENUM_ITEMS: GUID = GUID::from_u128(0x70629033_e363_4a28_a567_0db78006e6d7);
/// `System.Link.TargetParsingPath`.
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

/// The shell wants an apartment of its own kind, runs extensions of other programs and may stop to ask the user something. All
/// that stays on a thread nobody waits for longer than `limit`.
fn on_shell<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, result) = channel();
    std::thread::Builder::new().name("aether-shell".into()).spawn(move || {
        let Some(_apartment) = Apartment::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) else { return };
        let _ = done.send(work());
    }).ok()?;
    result.recv_timeout(limit).ok()
}

/// Takes a string the shell allocated.
fn taken(hr: i32, text: PWSTR) -> Option<String> {
    if text.is_null() { return None; }
    unsafe {
        let length = (0..32_768).take_while(|&i| *text.add(i) != 0).count();
        let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        CoTaskMemFree(text.cast());
        (hr >= 0).then_some(copy)
    }
}

/// A program, or an application Windows starts by its identity. The Start menu also has manuals, web pages and consoles of the
/// system, and what removes a program instead of starting it: none of that is an application.
fn is_an_application(name: &str, id: &str, target: &str) -> bool {
    if ["uninstall", "uninstaller", "desinstalar", "desinstalador"].iter().any(|word| has_words(name, word)) { return false; }
    if target.is_empty() || target.starts_with("::") { return id.starts_with(APPS_FOLDER); }
    let program = file_name(target);
    program.ends_with(".exe") && program != "msiexec.exe" && !program.starts_with("unins")
}

#[derive(Default)]
struct Index { entries: Vec<Entry>, names: HashSet<String> }

impl Index {
    /// Keeps the first application of each name. `target` costs a visit to the disk, so it is only asked for a new name.
    fn add(&mut self, name: String, id: String, target: impl FnOnce() -> String) {
        let folded = fold(&name);
        if folded.is_empty() || self.names.contains(&folded) { return; }
        let target = target();
        if !is_an_application(&folded, &id, &target) { return; }
        self.names.insert(folded);
        self.entries.push(Entry { name, id, target });
    }

    /// The folder behind «Todas las aplicaciones»: the Store applications and the shortcuts, with the names the user sees.
    fn add_apps_folder(&mut self) {
        unsafe {
            let mut raw = null_mut();
            let Some(folder) = Com::from(SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, null_mut(), &IID_ITEM, &mut raw), raw) else { return };
            // The slots are those of ShObjIdl_core.h in the same SDK.
            let bind: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> i32 = folder.method(3); // BindToHandler
            let mut raw = null_mut();
            let Some(items) = Com::from(bind(folder.raw(), null_mut(), &BHID_EnumItems, &IID_ENUM_ITEMS, &mut raw), raw) else { return };
            let next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> i32 = items.method(3); // Next
            loop {
                let mut raw = null_mut();
                let Some(item) = Com::from(next(items.raw(), 1, &mut raw, null_mut()), raw) else { return };
                let text = |form: SIGDN| {
                    let get: unsafe extern "system" fn(*mut c_void, SIGDN, *mut PWSTR) -> i32 = item.method(5); // GetDisplayName
                    let mut text = null_mut();
                    taken(get(item.raw(), form, &mut text), text)
                };
                if let (Some(name), Some(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                    self.add(name, format!("{APPS_FOLDER}{id}"), || item.cast(&IID_ITEM2).map_or(String::new(), |item| target_of(&item)));
                }
            }
        }
    }

    /// The shortcuts of the Start menu, by file name. The folder above has nearly all of them; these are the ones it leaves out
    /// and the English names of the ones that Windows shows translated.
    fn add_shortcuts(&mut self, folder: &Path, depth: u8) {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_dir() && depth > 0 { self.add_shortcuts(&path, depth - 1); }
            if !kind.is_file() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) { continue; }
            if let (Some(name), Some(id)) = (path.file_stem(), path.to_str()) {
                self.add(name.to_string_lossy().into_owned(), id.to_owned(), || {
                    let mut raw = null_mut();
                    let hr = unsafe { SHCreateItemFromParsingName(wide(id).as_ptr(), null_mut(), &IID_ITEM2, &mut raw) };
                    Com::from(hr, raw).map_or(String::new(), |item| target_of(&item))
                });
            }
        }
    }
}

/// `item` is an `IShellItem2`.
fn target_of(item: &Com) -> String {
    unsafe {
        let get: unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut PWSTR) -> i32 = item.method(17); // GetString
        let mut text = null_mut();
        taken(get(item.raw(), &TARGET, &mut text), text).unwrap_or_default()
    }
}

type List = (Instant, Arc<Vec<Entry>>);
static LIST: Mutex<Option<List>> = Mutex::new(None);
/// Reading the Start menu takes about half a second, so it is done before somebody waits for it as often as possible.
const READING: Duration = Duration::from_secs(5);
const FRESH: Duration = Duration::from_secs(60);

/// Reads the Start menu. With no time to wait it goes on by itself, for whoever asks next.
fn read_list(limit: Duration) -> Option<List> {
    on_shell(limit, || {
        let mut index = Index::default();
        index.add_apps_folder();
        for folder in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
            let mut text = null_mut();
            let hr = unsafe { SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT as u32, null_mut(), &mut text) };
            if let Some(folder) = taken(hr, text) { index.add_shortcuts(Path::new(&folder), 4); }
        }
        // An old list is better than an empty one.
        if index.entries.is_empty() { return None; }
        let list = (Instant::now(), Arc::new(index.entries));
        *LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some(list.clone());
        Some(list)
    })?
}

fn look_up(name: &str) -> Result<Entry, String> {
    const UNREADABLE: &str = "No se pudo leer la lista de aplicaciones de Windows.";
    let browser = browser_for(name);
    let kept = LIST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (read, list) = kept.or_else(|| read_list(READING)).ok_or(UNREADABLE)?;
    let entry = pick(name, &list, &browser).cloned();
    if read.elapsed() < FRESH { return entry; }
    if entry.is_ok() { read_list(Duration::ZERO); return entry; }
    // It may have been installed since the list was read.
    let (_, list) = read_list(READING).ok_or(UNREADABLE)?;
    pick(name, &list, &browser).cloned()
}

/// What a program adds to its own name without becoming another one.
const EDITION: [&str; 20] = [
    "new", "nuevo", "classic", "clasico", "beta", "dev", "developer", "edition", "canary", "nightly", "preview", "insiders", "desktop", "work", "or", "school", "personal",
    "trabajo", "bit", "for",
];

/// From 0 to 100, how well the name of an entry answers to what was asked. Both already folded.
fn rank(asked: &str, name: &str) -> u8 {
    if asked == name { return 100; }
    if let Some(app) = called(asked) {
        // «Word» is not WordPad and «Paint» is not a paint shop: only its own names, with nothing but a version or an edition behind.
        let edition = |rest: &str| rest.starts_with(' ') && rest.split_whitespace().all(|word| EDITION.contains(&word) || word.contains(|c: char| c.is_ascii_digit()));
        let begins = |own: &&str| name.strip_prefix(*own).is_some_and(edition);
        return app.names.iter().position(|own| *own == name).map_or(if app.names.iter().any(begins) { 80 } else { 0 }, |place| 99 - place as u8);
    }
    let found = found(asked, &name.split(' ').collect::<Vec<_>>());
    if found < 0.8 { 0 } else { (found * 60.0 + 20.0 * (letters(asked) / letters(name)).min(1.0)) as u8 }
}

fn pick<'a>(name: &str, index: &'a [Entry], browser: &str) -> Result<&'a Entry, String> {
    // None of these signs is in the Start menu, and all of them are in paths, addresses and command lines.
    if name.contains(['\\', '/', ':', '"', '<', '>', '|', '%']) { return Err("Las aplicaciones se abren por su nombre en el menú Inicio, no con rutas, direcciones ni comandos.".into()); }
    let folded = fold(name);
    let chosen = ANY_BROWSER.contains(&bare(&folded)).then(|| running_as(browser).map_or_else(|| stem(browser), |app| app.names[0].to_owned()));
    let folded = chosen.unwrap_or(folded);
    let ranked: Vec<(u8, &Entry)> = index.iter().map(|entry| {
        let own = fold(&entry.name);
        (rank(&folded, &own).max(rank(bare(&folded), &own)), entry)
    }).collect();
    let top = ranked.iter().map(|(score, _)| *score).max().unwrap_or(0);
    let first: Vec<&Entry> = ranked.iter().filter(|(score, _)| *score == top).map(|(_, entry)| *entry).collect();
    match first.as_slice() {
        _ if top == 0 => Err(format!("No hay ninguna aplicación instalada que se llame «{}».", plain(name, 60))),
        [one] => Ok(one),
        [one, ..] if top >= IS => Ok(one),
        several => Err(format!("Hay varias aplicaciones con ese nombre: {}.", several.iter().take(4).map(|e| plain(&e.name, 60)).collect::<Vec<_>>().join(", "))),
    }
}

/// Whether it leads to something the hands may not touch. A Store application has no file to look at: its name and the one of
/// its package are all there is to go by.
fn barred(name: &str, id: &str, target: &str, forbidden: &dyn Fn(&str) -> bool) -> bool {
    // The box that runs whatever is typed in it.
    if id.ends_with("Microsoft.Windows.Shell.RunDialog") { return true; }
    let name = fold(name);
    // «Microsoft.WindowsTerminal_8wekyb3d8bbwe!App» is windowsterminal.
    let package = id.strip_prefix(APPS_FOLDER).filter(|id| id.contains('!')).unwrap_or("");
    let package = package.split(['_', '!']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_lowercase();
    let by_name = APPS.iter().filter(|app| app.names.iter().any(|own| has_words(&name, own))).flat_map(|app| app.processes).map(|p| p.to_string());
    let guesses = [package, name.replace(' ', "")].into_iter().filter(|stem| !stem.is_empty()).map(|stem| format!("{stem}.exe"));
    let target = Some(file_name(target)).filter(|program| !program.is_empty());
    target.into_iter().chain(guesses).chain(by_name).any(|process| forbidden(&process))
}

/// Never ask a model to work around a protected program or the user's cancellation.
pub(crate) enum LaunchError { Refused(String), Failed(String) }

impl From<String> for LaunchError {
    fn from(why: String) -> Self { Self::Failed(why) }
}

impl From<LaunchError> for crate::Status {
    fn from(error: LaunchError) -> Self {
        match error { LaunchError::Refused(why) => Self::Refused(why), LaunchError::Failed(why) => Self::Failed(why) }
    }
}

/// The entry always comes from the list, so nothing that was asked for reaches the shell.
fn start(entry: &Entry) -> Result<(), LaunchError> {
    let file = wide(&entry.id);
    let mut ask = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Without NOASYNC the shell may still be working when this thread ends, and the application never starts.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut ask) } != 0 { return Ok(()); }
    let code = unsafe { GetLastError() };
    let name = plain(&entry.name, 60);
    Err(if code == ERROR_CANCELLED { LaunchError::Refused(format!("{name} pide permisos de administrador y no se le dieron.")) }
        else { LaunchError::Failed(format!("Windows no pudo abrir {name} (error {code}).")) })
}

/// Starts an installed application by the name in the Start menu. Never a path, a command line or a document.
pub fn launch(name: &str) -> Result<(), String> {
    launch_named(name).map(drop).map_err(|error| match error { LaunchError::Refused(why) | LaunchError::Failed(why) => why })
}

/// The display name helps the worker check which window actually opened.
pub(crate) fn launch_named(name: &str) -> Result<String, LaunchError> {
    let forbidden = |process: &str| crate::risk::forbidden(process, "");
    let refusal = |name: &str| Err(LaunchError::Refused(format!("{} no se abre desde Inicio: es una aplicación protegida.", plain(name, 60))));
    // Said before looking for it, so that a terminal is refused as one whatever it is called here.
    if barred(name, "", "", &forbidden) { return refusal(name); }
    let entry = look_up(name)?;
    if barred(&entry.name, &entry.id, &entry.target, &forbidden) { return refusal(&entry.name); }
    let shown = plain(&entry.name, 60);
    on_shell(Duration::from_secs(6), move || start(&entry).map(|()| entry.name))
        .unwrap_or_else(|| Err(LaunchError::Failed(format!("{shown} no ha terminado de abrirse: puede que Windows esté pidiendo permiso."))))
}

/// Whether the worker knows this profile or can find the app. The first Start menu lookup takes about half a second.
pub fn installed(name: &str) -> bool { Shell::named(name).is_some() || look_up(name).is_ok() }

// ---- The desktop ------------------------------------------------------------------------------------------------------------

struct Desktop(HDESK);
impl Drop for Desktop {
    fn drop(&mut self) { unsafe { CloseDesktop(self.0); } }
}

/// The lock screen and the elevation prompt are desktops of their own, which this process may not even open.
fn on_default_desktop() -> bool {
    let desktop = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if desktop.is_null() { return false; }
    let desktop = Desktop(desktop);
    let mut name = [0u16; 64];
    let mut size = 0;
    let read = unsafe { GetUserObjectInformationW(desktop.0, UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, &mut size) } != 0;
    read && until_nul(&name).eq_ignore_ascii_case("Default")
}

/// Zero is locked and one is not; Windows 7 had them the other way round. When Windows does not say (-1), the desktop that is on
/// screen decides.
fn says_locked(flags: i32) -> bool { flags == WTS_SESSIONSTATE_LOCK as i32 }

fn locked() -> bool {
    const THIS_SESSION: u32 = u32::MAX;
    let mut data: PWSTR = null_mut();
    let mut size = 0;
    unsafe {
        if WTSQuerySessionInformationW(null_mut(), THIS_SESSION, WTSSessionInfoEx, &mut data, &mut size) == 0 || data.is_null() { return false; }
        let whole = size as usize >= size_of::<WTSINFOEXW>();
        let info = data.cast::<WTSINFOEXW>();
        let locked = whole && (*info).Level == 1 && says_locked((*info).Data.WTSInfoExLevel1.SessionFlags);
        WTSFreeMemory(data.cast());
        locked
    }
}

/// The normal desktop is on screen: no lock screen, no elevation prompt.
pub fn desktop_ready() -> Result<(), String> {
    if locked() { return Err("La sesión de Windows está bloqueada.".into()); }
    if !on_default_desktop() { return Err("Windows muestra una pantalla protegida (bloqueo o petición de permisos), y ahí solo puede actuar el usuario.".into()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(process: &str, title: &str) -> Window {
        let rect = Rect { left: 0, top: 0, right: 800, bottom: 600 };
        Window { hwnd: 1, pid: 1, process: process.into(), title: title.into(), class: String::new(), rect, monitor: 0, minimized: false, elevated: false }
    }

    fn open() -> Vec<Window> {
        vec![
            window("windowsterminal.exe", "aether"),
            window("chrome.exe", "(3) WhatsApp - Google Chrome"),
            window("chrome.exe", "Steam: ofertas de la semana - Google Chrome"),
            window("msedge.exe", "Bandeja de entrada - Outlook y 2 páginas más - Personal: Microsoft Edge"),
            window("explorer.exe", "Descargas"),
            window("notepad.exe", "lista de la compra.txt: Bloc de notas"),
            window("code.exe", "lib.rs - aether - Visual Studio Code"),
            window("winword.exe", "Informe trimestral 2025.docx - Word"),
            window("applicationframehost.exe", "Sin identificar"),
            window("systemsettings.exe", "Configuración"),
            window("spotify.exe", "Rosalía - Berghain"),
            window("photoshop.exe", "cartel.psd @ 50% (RGB/8) - Adobe Photoshop 2026"),
        ]
    }

    fn found_in(name: &str, windows: &[Window]) -> Option<String> { best(name, windows, ENOUGH, "chrome.exe").map(|w| w.process.clone()) }

    #[test]
    fn an_unrelated_foreground_window_is_not_proof_of_a_launch() {
        let windows = open();
        assert!(launched("calculadora", "Calculator", &windows).is_none());
        let found = launched("mi editor", "Bloc de notas", &windows).unwrap();
        assert_eq!(found.process, "notepad.exe");
        assert_eq!(launched("spotify", "Spotify Music", &windows).unwrap().process, "spotify.exe");
    }

    #[test]
    fn a_window_is_found_by_what_people_call_its_application() {
        let open = open();
        for (name, process) in [
            ("Chrome", "chrome.exe"), ("google chrome", "chrome.exe"), ("Explorador de archivos", "explorer.exe"), ("file explorer", "explorer.exe"),
            ("bloc de notas", "notepad.exe"), ("Notepad", "notepad.exe"), ("vscode", "code.exe"), ("Visual Studio Code", "code.exe"), ("word", "winword.exe"),
            ("configuracion", "systemsettings.exe"), ("Configuración", "systemsettings.exe"), ("ajustes", "systemsettings.exe"), ("spotify", "spotify.exe"),
            ("la ventana de Word", "winword.exe"), ("adobe photoshop", "photoshop.exe"), ("spotfy", "spotify.exe"), ("Photoshop.exe", "photoshop.exe"), ("chrome.exe", "chrome.exe"),
        ] {
            assert_eq!(found_in(name, &open).as_deref(), Some(process), "{name}");
        }
    }

    #[test]
    fn a_window_is_found_by_its_title_with_or_without_accents() {
        let open = open();
        for (name, process) in [
            ("descargas", "explorer.exe"), ("rosalia berghain", "spotify.exe"), ("informe trimestral", "winword.exe"), ("el informe trimestral en word", "winword.exe"),
            ("lib.rs - aether - Visual Studio Code", "code.exe"), ("lista de la compra", "notepad.exe"), ("ROSALI\u{301}A", "spotify.exe"),
        ] {
            assert_eq!(found_in(name, &open).as_deref(), Some(process), "{name}");
        }
    }

    #[test]
    fn the_browser_is_the_users_own_or_else_any() {
        let edge = window("msedge.exe", "Inicio - Microsoft Edge");
        let chrome = window("chrome.exe", "Inicio - Google Chrome");
        let both = [edge.clone(), chrome];
        assert_eq!(best("el navegador", &both, ENOUGH, "chrome.exe").unwrap().process, "chrome.exe");
        assert_eq!(best("navegador", &both, ENOUGH, "").unwrap().process, "msedge.exe", "the one in front when Windows does not say");
        assert_eq!(best("navegador", &[edge], ENOUGH, "chrome.exe").unwrap().process, "msedge.exe");
        assert_eq!(found_in("navegador", &[window("winword.exe", "El navegador - Word")]), None);
        assert!(best("navegador", &[window("", "Protegida")], ENOUGH, "").is_none(), "two things that are not known are not the same one");
    }

    #[test]
    fn a_site_open_in_the_browser_answers_to_its_name() {
        let open = open();
        assert!(best("whatsapp", &open, IS, "").unwrap().title.contains("WhatsApp"));
        assert!(best("outlook", &open, IS, "").unwrap().title.contains("Outlook"));
        assert_eq!(signature("Correo - Ana - Outlook and 3 more pages - Work - Microsoft Edge", true).as_deref(), Some("work"), "a profile hides the site, and nothing is guessed");
    }

    #[test]
    fn no_window_is_better_than_the_wrong_one() {
        let open = open();
        for name in ["", "   ", "de la", "telegram", "excel", "firefox", "paint", "informe anual de ventas", "informe trimestral 2025 en excel", "of", "a", "photos"] {
            assert_eq!(found_in(name, &open), None, "{name}");
        }
        let talks = [window("chrome.exe", "Word of the day - Merriam-Webster - Google Chrome")];
        assert_eq!(found_in("word", &talks), None, "a page that mentions an application is not the application");
        assert_eq!(found_in("factura 2025", &[window("acrobat.exe", "Factura 2024.pdf")]), None);
    }

    #[test]
    fn opening_an_application_never_settles_for_a_page_about_it() {
        let open = open();
        assert_eq!(found_in("steam", &open).as_deref(), Some("chrome.exe"));
        assert!(best("steam", &open, IS, "").is_none());
        assert_eq!(best("spotify", &open, IS, "").unwrap().process, "spotify.exe");
    }

    #[test]
    fn between_equals_the_window_in_front_wins() {
        let two = [Window { hwnd: 7, ..window("winword.exe", "Uno - Word") }, Window { hwnd: 8, ..window("winword.exe", "Dos - Word") }];
        assert_eq!(best("word", &two, ENOUGH, "").unwrap().hwnd, 7);
        assert_eq!(best("dos", &two, ENOUGH, "").unwrap().hwnd, 8);
    }

    #[test]
    fn one_slip_of_the_finger_is_forgiven_and_two_are_not() {
        for (a, b) in [("chorme", "chrome"), ("whatsap", "whatsapp"), ("calculadira", "calculadora"), ("discordd", "discord")] { assert!(one_slip(a, b), "{a}"); }
        for (a, b) in [("cohrem", "chrome"), ("spotify", "shopify"), ("abc", "xyz")] { assert!(!one_slip(a, b), "{a}"); }
    }

    #[test]
    fn alt_tab_offers_what_has_a_name_and_stands_for_itself() {
        assert!(offered(0, true, true));
        assert!(!offered(0, false, true), "nothing to call it");
        assert!(!offered(0, true, false), "a dialog of a window that is already there");
        assert!(!offered(WS_EX_TOOLWINDOW, true, true));
        assert!(!offered(WS_EX_NOACTIVATE, true, true));
        assert!(offered(WS_EX_APPWINDOW | WS_EX_TOOLWINDOW, true, false), "the application asked for it");
    }

    #[test]
    fn a_window_belongs_to_the_monitor_with_most_of_it() {
        let monitor = |index, left, right| Monitor { index, rect: Rect { left, top: 0, right, bottom: 1080 }, primary: index == 0, scale_percent: 100 };
        let two = [monitor(0, 0, 1920), monitor(1, -1920, 0)];
        let at = |left, right| monitor_of(Rect { left, top: 100, right, bottom: 500 }, &two);
        assert_eq!((at(10, 500), at(-900, -100), at(-300, 100), at(-100, 300)), (0, 1, 1, 0));
        assert_eq!((at(5000, 5400), at(-5000, -4600)), (0, 1), "outside both, the nearest");
        assert_eq!(monitor_of(Rect { left: 0, top: 0, right: 9, bottom: 9 }, &[]), 0);
    }

    fn menu(names: &[&str]) -> Vec<Entry> { names.iter().map(|name| Entry { name: (*name).into(), id: format!("{APPS_FOLDER}{name}"), target: String::new() }).collect() }
    fn picked(name: &str, index: &[Entry]) -> Option<String> { pick(name, index, "msedge.exe").ok().map(|e| e.name.clone()) }

    #[test]
    fn an_application_is_started_by_its_name_in_either_language() {
        let spanish = menu(&["Bloc de notas", "Calculadora", "Configuración", "Explorador de archivos", "Microsoft Edge", "Google Chrome", "Word", "Visual Studio Code", "WhatsApp"]);
        let english = menu(&["Notepad", "Calculator", "Settings", "File Explorer", "Microsoft Edge", "Google Chrome", "Word", "Visual Studio Code", "WhatsApp"]);
        for (name, place) in [
            ("bloc de notas", 0), ("notepad", 0), ("calculadora", 1), ("la calculadora", 1), ("configuracion", 2), ("ajustes", 2), ("explorador", 3),
            ("navegador", 4), ("el navegador", 4), ("edge", 4), ("chrome", 5), ("Word", 6), ("vscode", 7), ("wasap", 8),
        ] {
            assert_eq!(picked(name, &spanish).as_ref(), Some(&spanish[place].name), "{name}");
            assert_eq!(picked(name, &english).as_ref(), Some(&english[place].name), "{name}");
        }
    }

    #[test]
    fn the_name_that_fits_best_is_started_and_a_doubt_is_told() {
        let index = menu(&["Visual Studio 2026", "Visual Studio Code", "Adobe Photoshop 2026", "Zoom Workplace", "Notepad++", "Notepad", "Steam", "Outlook (new)"]);
        for (name, start) in [
            ("photoshop", "Adobe Photoshop 2026"), ("photosop", "Adobe Photoshop 2026"), ("zoom", "Zoom Workplace"), ("notepad", "Notepad"), ("notepad++", "Notepad++"),
            ("outlook", "Outlook (new)"), ("visual studio 2026", "Visual Studio 2026"),
        ] {
            assert_eq!(picked(name, &index).as_deref(), Some(start), "{name}");
        }
        let doubt = pick("visual studio", &index, "").unwrap_err();
        assert!(doubt.contains("Visual Studio 2026") && doubt.contains("Visual Studio Code"), "{doubt}");
    }

    #[test]
    fn what_is_not_a_name_of_the_start_menu_starts_nothing() {
        let index = menu(&["Google Chrome", "WordPad", "Paint Shop", "Bloc de notas", "Microsoft Edge"]);
        for name in [
            "", "  ", "C:\\Windows\\System32\\cmd.exe", "https://google.com/chrome", "chrome.exe --incognito https", "shell:AppsFolder\\Chrome", "ms-settings:privacy",
            "\\\\servidor\\compartido", "informe.docx", "%COMSPEC%", "word", "paint", "excel", "chrome & calc", "-", "e",
        ] {
            assert!(pick(name, &index, "").is_err(), "{name}");
        }
        assert!(pick("navegador", &index, "").is_err(), "without a default browser there is nothing to choose by");
    }

    #[test]
    fn the_index_keeps_one_application_of_each_name_and_nothing_else() {
        let mut index = Index::default();
        let app = |id: &str| format!("{APPS_FOLDER}{id}");
        let mut add = |name: &str, id: String, target: &str| index.add(name.into(), id, || target.into());
        add("Manual de Zoom", app("manual"), "C:\\Zoom\\manual.chm");
        add("Zoom", app("pagina"), "https://zoom.com");
        add("Zoom", app("Zoom"), "C:\\Zoom\\Zoom.EXE");
        add("zoom", "C:\\Menu\\zoom.lnk".into(), "C:\\Otro\\zoom.exe");
        add("Desinstalar Zoom", app("fuera"), "C:\\Zoom\\Zoom.exe");
        add("Quitar Zoom", app("quitar"), "C:\\Zoom\\unins000.exe");
        add("Quitar Steam", app("msi"), "C:\\Windows\\System32\\msiexec.exe");
        add("Calculadora", app("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), "");
        add("Explorador de archivos", app("Microsoft.Windows.Explorer"), "::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}");
        add("Visor de eventos", app("eventos"), "C:\\Windows\\System32\\eventvwr.msc");
        add("Roto", "C:\\Menu\\Roto.lnk".into(), "");
        add("…", app("sin nombre"), "C:\\a.exe");
        index.add("Zoom".into(), app("otra vez"), || panic!("a name that is already there is not worth a visit to the disk"));
        let kept: Vec<&str> = index.entries.iter().map(|e| e.id.rsplit('\\').next().unwrap()).collect();
        assert_eq!(kept, ["Zoom", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "Microsoft.Windows.Explorer"]);
    }

    #[test]
    fn shortcuts_to_terminals_and_keys_stay_barred_even_with_dedicated_console_profiles() {
        let list = ["windowsterminal.exe", "cmd.exe", "powershell.exe", "regedit.exe", "wsl.exe", "bitwarden.exe", "keepassxc.exe"];
        let forbidden = |process: &str| { assert!(process.len() > 4, "a program without a name says nothing"); list.contains(&process) };
        let store = |package: &str| format!("{APPS_FOLDER}{package}");
        for (name, id, target) in [
            ("Terminal", store("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"), ""),
            ("Una terminal", String::new(), ""),
            ("Developer Command Prompt for VS 2026", store("{1AC14E77}\\vs"), ""),
            ("Node.js", store("{6D809377}\\node"), "C:\\Windows\\System32\\cmd.exe"),
            ("Símbolo del sistema", String::new(), ""),
            ("Editor del Registro", store("{F38BF404}\\regedit.exe"), "C:\\Windows\\regedit.exe"),
            ("Ubuntu 26.04 LTS", store("CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc!ubuntu"), ""),
            ("Bóveda", store("8bitSolutionsLLC.Bitwarden_h4e712dmw3xyy!App"), ""),
            ("KeePassXC", store("KeePassXC"), ""),
            ("Ejecutar", store("Microsoft.Windows.Shell.RunDialog"), ""),
        ] {
            assert!(barred(name, &id, target, &forbidden), "{name}");
        }
        for (name, id, target) in [
            ("Calculadora", store("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), ""),
            ("Google Chrome", store("Chrome"), "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"),
        ] {
            assert!(!barred(name, &id, target, &forbidden), "{name}");
        }
    }

    #[test]
    fn only_zero_means_the_session_is_locked() { assert_eq!((says_locked(0), says_locked(1), says_locked(-1)), (true, false, false)); }

    #[test]
    fn reading_the_open_windows_only_gives_what_alt_tab_would() {
        let monitors = [Monitor { index: 3, rect: Rect { left: 0, top: 0, right: 1920, bottom: 1080 }, primary: true, scale_percent: 100 }];
        for window in windows(&monitors) {
            assert!(window.hwnd != 0 && window.pid != 0 && window.monitor == 3);
            assert!(!window.process.is_empty() || window.elevated, "a program nobody can name counts as elevated");
            assert_eq!(window.process, window.process.to_lowercase());
        }
        let _ = (foreground(&monitors), under(Point { x: 5, y: 5 }, &monitors), desktop_ready(), default_browser());
    }

    #[test]
    fn our_own_process_is_not_above_itself() {
        let (name, elevated) = program(std::process::id());
        assert!(name.ends_with(".exe") && !elevated);
        assert_eq!(program(0), (String::new(), true));
    }

    #[test]
    fn the_start_menu_can_be_read_twice_without_reading_it_twice() {
        assert!(!installed("un programa que nadie ha escrito todavía"));
        let Some((read, list)) = LIST.lock().unwrap().clone() else { return };
        assert!(list.iter().all(|entry| !entry.name.is_empty() && !entry.id.is_empty()));
        assert!(list.iter().any(|entry| installed(&entry.name)));
        assert_eq!(LIST.lock().unwrap().as_ref().map(|(at, _)| *at), Some(read));
    }

    /// Run it with the rules of `risk` in place: every name here has to end in a program they forbid.
    #[test]
    fn the_rules_know_every_program_that_is_turned_away() {
        for name in ["terminal", "powershell", "cmd", "git bash", "ubuntu", "regedit", "1password", "bitwarden", "keepass", "keepassxc"] {
            assert!(barred(name, "", "", &|process| crate::risk::forbidden(process, "")), "{name}");
        }
        assert!(!barred("calculadora", "", "", &|process| crate::risk::forbidden(process, "")));
    }

    #[test]
    #[ignore = "starts the calculator and changes the window in front"]
    fn the_calculator_opens_and_comes_to_the_front() {
        launch("calculadora").unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let open = windows(&[]);
            if let Some(window) = running("calculadora", &open) {
                focus(window.hwnd).unwrap();
                assert_eq!(foreground(&[]).unwrap().process, window.process);
                return;
            }
            assert!(Instant::now() < end, "no window appeared");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
