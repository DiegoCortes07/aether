//! A console the worker starts itself. No PATH lookup, model-supplied arguments, shell integration, inherited RPC pipes,
//! existing tabs or trust in window titles. Its process handle stays open for the lifetime of the binding.
use super::{integrity, taken, wide, Handle, LaunchError};
use crate::grammar::plain;
use crate::Window;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetCurrentProcess, WaitForSingleObject, CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_Profile, FOLDERID_ProgramFiles, FOLDERID_System, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shell { Cmd, PowerShell, Pwsh }

impl Shell {
    /// Exact aliases only. In particular, do not fold away punctuation as the Start menu search does.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let name = plain(name.trim());
        let bare = match name.split_once(' ') {
            Some(("a" | "the" | "el" | "la" | "un" | "una", rest)) => rest,
            _ => name.as_str(),
        };
        match bare {
            "terminal" | "windows terminal" | "terminal de windows" | "terminal de cmd" | "consola" | "consola de comandos" |
            "console" | "cmd" | "cmd.exe" | "simbolo del sistema" | "command prompt" => Some(Self::Cmd),
            "windows powershell" | "powershell" | "powershell.exe" | "consola de powershell" | "terminal de powershell" => Some(Self::PowerShell),
            "pwsh" | "pwsh.exe" | "powershell 7" => Some(Self::Pwsh),
            _ => None,
        }
    }

    fn client(self, system: &str) -> Result<String, String> {
        Ok(match self {
            Self::Cmd => format!(r#""{system}\cmd.exe" /d"#),
            Self::PowerShell => format!(r#""{system}\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile"#),
            Self::Pwsh => {
                let pwsh = format!(r"{}\PowerShell\7\pwsh.exe", folder(&FOLDERID_ProgramFiles)?);
                if !std::path::Path::new(&pwsh).is_file() { return Err("No encontré PowerShell 7 en Archivos de programa.".into()); }
                format!(r#""{pwsh}" -NoLogo -NoProfile"#)
            }
        })
    }
}

fn folder(id: &GUID) -> Result<String, String> {
    let mut text = null_mut();
    let hr = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, null_mut(), &mut text) };
    taken(hr, text).filter(|path| path.as_bytes().get(1..3).is_some_and(|s| s == b":\\") && !path.contains('"'))
        .ok_or_else(|| "No se encontró una carpeta local de Windows para la consola.".into())
}

/// Give the shell the usual Windows locations, not Aether's provider keys or agent environment.
fn environment() -> Vec<u16> {
    let mut block = Vec::new();
    for key in ["APPDATA", "COMPUTERNAME", "ComSpec", "HOMEDRIVE", "HOMEPATH", "LOCALAPPDATA", "OS", "Path", "PATHEXT", "PROCESSOR_ARCHITECTURE",
        "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "SystemDrive", "SystemRoot", "TEMP", "TMP", "USERNAME", "USERPROFILE", "windir"] {
        if let Ok(value) = std::env::var(key) { block.extend(wide(&format!("{key}={value}"))); }
    }
    if block.is_empty() { block.push(0); }
    block.push(0);
    block
}

struct Host { pid: u32, hwnd: Option<isize> }

impl Host {
    fn matches(&self, w: &Window, alive: bool) -> bool {
        alive && w.pid == self.pid && w.hwnd != 0 && !w.elevated && w.process.eq_ignore_ascii_case("conhost.exe")
            && w.class.eq_ignore_ascii_case("ConsoleWindowClass")
    }

    fn bind(&mut self, w: &Window, alive: bool) -> bool {
        if !self.matches(w, alive) { return false; }
        *self.hwnd.get_or_insert(w.hwnd) == w.hwnd
    }

    fn owns(&self, w: &Window, alive: bool) -> bool { self.hwnd == Some(w.hwnd) && self.matches(w, alive) }
}

pub(crate) struct Console {
    pub(crate) shell: Shell,
    process: Handle,
    host: Host,
}

impl Console {
    pub(crate) fn start(shell: Shell) -> Result<Self, LaunchError> {
        // Even if Aether itself was started as administrator, never start an elevated command prompt.
        if integrity(unsafe { GetCurrentProcess() }).is_none_or(|level| level >= 0x3000) {
            return Err(LaunchError::Refused("No puedo abrir una consola sin privilegios de administrador desde esta sesión.".into()));
        }
        let system = folder(&FOLDERID_System)?;
        let host = format!(r"{system}\conhost.exe");
        let mut line = wide(&format!(r#""{host}" -- {}"#, shell.client(&system)?));
        let (application, home, env) = (wide(&host), wide(&folder(&FOLDERID_Profile)?), environment());
        let startup = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: nul-terminated buffers outlive the call, the command line is writable and the environment doubly terminated.
        // No inherited handles or breakaway: closing the worker's job also ends this dedicated console.
        let started = unsafe {
            CreateProcessW(application.as_ptr(), line.as_mut_ptr(), null(), null(), 0, CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(), home.as_ptr(), &startup, &mut info)
        };
        if started == 0 { return Err(LaunchError::Failed(format!("Windows no pudo abrir la consola: {}", std::io::Error::last_os_error()))); }
        drop(Handle(info.hThread));
        Ok(Self { shell, process: Handle(info.hProcess), host: Host { pid: info.dwProcessId, hwnd: None } })
    }

    pub(crate) fn alive(&self) -> bool { unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_TIMEOUT } }

    pub(crate) fn bind(&mut self, w: &Window) -> bool { self.host.bind(w, self.alive()) }
    pub(crate) fn owns(&self, w: &Window) -> bool { self.host.owns(w, self.alive()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;

    #[test]
    fn a_terminal_order_is_a_profile_not_a_command_line() {
        for name in ["Terminal", "una consola", "el símbolo del sistema", "a terminal", "CMD.exe", "command prompt"] {
            assert_eq!(Shell::named(name), Some(Shell::Cmd), "{name}");
        }
        assert_eq!(Shell::named("Windows PowerShell"), Some(Shell::PowerShell));
        assert_eq!(Shell::named("pwsh"), Some(Shell::Pwsh));
        let system = r"C:\Windows Test\System32";
        assert_eq!(Shell::Cmd.client(system).unwrap(), r#""C:\Windows Test\System32\cmd.exe" /d"#);
        assert_eq!(Shell::PowerShell.client(system).unwrap(), r#""C:\Windows Test\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile"#);
        for name in ["cmd /c dir", "cmd.exe /k", "cmd & dir", "pwsh -File x", "powershell -Command dir", "terminal\ncmd", "terminal de un agente",
            "git bash", "wt new-tab", "conhost", "Windows Terminal Preview", r"C:\Tools\cmd.exe", "my powershell", "terminal.exe"] {
            assert_eq!(Shell::named(name), None, "{name}");
        }
    }

    #[test]
    fn an_unambiguous_order_uses_the_worker_without_a_fuzzy_start_menu_match() {
        use crate::{instant, Act};
        for goal in ["abre una terminal", "abre la consola de comandos", "open a terminal", "abre el símbolo del sistema", "abre PowerShell"] {
            let plan = instant::plan(goal, &super::super::installed).unwrap();
            assert!(matches!(&plan[..], [Act::Open { app }] if Shell::named(app).is_some()), "{goal}");
        }
        assert_eq!(instant::plan("abre cmd y ejecuta dir", &super::super::installed), None);
    }

    #[test]
    fn the_live_host_and_its_bound_window_count_not_the_title_or_some_other_console() {
        let window = Window {
            hwnd: 15, pid: 712, process: "conhost.exe".into(), title: "An arbitrary title".into(), class: "ConsoleWindowClass".into(),
            rect: Rect { left: 0, top: 0, right: 800, bottom: 600 }, monitor: 1, minimized: false, elevated: false,
        };
        let mut host = Host { pid: 712, hwnd: None };
        assert!(!host.owns(&window, true));
        assert!(!host.bind(&Window { pid: 99, ..window.clone() }, true));
        assert!(!host.bind(&window, false));
        assert!(host.bind(&window, true));
        assert!(host.owns(&Window { title: "Renamed".into(), ..window.clone() }, true));
        assert!(!host.owns(&window, false));
        for other in [
            Window { pid: 99, ..window.clone() }, Window { hwnd: 22, ..window.clone() },
            Window { elevated: true, ..window.clone() }, Window { process: "aether.exe".into(), ..window.clone() },
            Window { class: "CASCADIA_HOSTING_WINDOW_CLASS".into(), ..window.clone() },
        ] {
            assert!(!host.bind(&other, true) && !host.owns(&other, true));
        }
        assert!(host.owns(&window, true));
    }
}
