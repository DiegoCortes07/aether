//! Fail-closed operations against one explicitly selected top-level window.
//!
//! This module deliberately does not enumerate windows or capture a desktop.  Its
//! public-to-the-parent operations are intended to run only inside the isolated,
//! killable computer-use worker.

use super::Target;

const MAX_WIDTH: u32 = 1280;
const MAX_HEIGHT: u32 = 720;
const MAX_PIXELS: usize = 1280 * 720;
const MAX_PNG_BYTES: usize = 384 * 1024;

fn bounded_dims(width: i32, height: i32) -> Option<(u32, u32)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let (w, h) = (width as u32, height as u32);
    if w > 16_384 || h > 16_384 || (w as usize).checked_mul(h as usize)? > 8 * 1024 * 1024 {
        return None;
    }
    let ratio = (MAX_WIDTH as f64 / w as f64)
        .min(MAX_HEIGHT as f64 / h as f64)
        .min(1.0);
    Some((
        (w as f64 * ratio).floor().max(1.0) as u32,
        (h as f64 * ratio).floor().max(1.0) as u32,
    ))
}

fn scale_bgrx_to_rgb(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    let source_len = (sw as usize).checked_mul(sh as usize)?.checked_mul(4)?;
    let output_len = (dw as usize).checked_mul(dh as usize)?.checked_mul(3)?;
    if sw == 0
        || sh == 0
        || dw == 0
        || dh == 0
        || dw > MAX_WIDTH
        || dh > MAX_HEIGHT
        || (dw as usize).checked_mul(dh as usize)? > MAX_PIXELS
        || src.len() < source_len
    {
        return None;
    }
    let mut out = Vec::with_capacity(output_len);
    for y in 0..dh {
        let sy = (y as u64 * sh as u64 / dh as u64) as usize;
        for x in 0..dw {
            let sx = (x as u64 * sw as u64 / dw as u64) as usize;
            let i = (sy * sw as usize + sx) * 4;
            out.extend_from_slice(&[src[i + 2], src[i + 1], src[i]]);
        }
    }
    Some(out)
}

fn useful_pixels(rgb: &[u8]) -> bool {
    if rgb.is_empty() || rgb.len() % 3 != 0 {
        return false;
    }
    let mut nonblack = 0usize;
    let mut min = [255u8; 3];
    let mut max = [0u8; 3];
    for p in rgb.chunks_exact(3) {
        if p.iter().any(|v| *v > 8) {
            nonblack += 1;
        }
        for c in 0..3 {
            min[c] = min[c].min(p[c]);
            max[c] = max[c].max(p[c]);
        }
    }
    nonblack >= (rgb.len() / 3).max(1) / 100 && (0..3).any(|c| max[c] - min[c] > 2)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::OsString,
        mem::{size_of, zeroed},
        os::windows::ffi::OsStringExt,
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, POINT, RECT},
        Graphics::Gdi::{
            ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
        },
        Security::{GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY},
        System::{
            StationsAndDesktops::{
                CloseDesktop, GetThreadDesktop, GetUserObjectInformationW, OpenInputDesktop,
                UOI_NAME,
            },
            Threading::{
                GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEINPUT, VK_CONTROL, VK_LBUTTON, VK_MBUTTON, VK_MENU,
                VK_RBUTTON, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
            },
            WindowsAndMessaging::{
                GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetParent,
                GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, IsWindow, IsWindowVisible, WindowFromPoint, GA_ROOT,
                GWLP_HWNDPARENT, GW_OWNER,
            },
        },
    };

    struct Handle(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    CloseHandle(self.0);
                }
            }
        }
    }
    struct Dc(HDC);
    impl Drop for Dc {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    DeleteDC(self.0);
                }
            }
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    DeleteObject(self.0);
                }
            }
        }
    }
    struct Desktop(windows_sys::Win32::System::StationsAndDesktops::HDESK);
    impl Drop for Desktop {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    CloseDesktop(self.0);
                }
            }
        }
    }

    fn text(hwnd: HWND, class: bool) -> Result<String, String> {
        let mut buf = vec![0u16; 2048];
        let n = unsafe {
            if class {
                GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32)
            } else {
                GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32)
            }
        };
        if n <= 0 {
            return Err("window text unavailable".into());
        }
        if n as usize == buf.len() - 1 {
            return Err("window identity text exceeds limit".into());
        }
        Ok(String::from_utf16_lossy(&buf[..n as usize]))
    }
    fn process_path(pid: u32) -> Result<String, String> {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return Err("cannot open window process".into());
        }
        let _h = Handle(h);
        let mut buf = vec![0u16; 32768];
        let mut n = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) } == 0 {
            return Err("cannot identify window process".into());
        }
        Ok(OsString::from_wide(&buf[..n as usize])
            .to_string_lossy()
            .into_owned())
    }
    fn created(pid: u32) -> Result<u64, String> {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return Err("cannot open window process".into());
        }
        let _h = Handle(h);
        let (mut creation, mut exit, mut kernel, mut user) =
            unsafe { (zeroed(), zeroed(), zeroed(), zeroed()) };
        if unsafe { GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
            return Err("cannot read process creation time".into());
        }
        Ok(((creation.dwHighDateTime as u32 as u64) << 32) | creation.dwLowDateTime as u32 as u64)
    }
    fn integrity(pid: u32) -> Result<u32, String> {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err("cannot inspect process integrity".into());
        }
        let _process = Handle(process);
        let mut token = null_mut();
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 || token.is_null() {
            return Err("cannot inspect process integrity".into());
        }
        let _token = Handle(token);
        let mut needed = 0u32;
        unsafe {
            GetTokenInformation(token, TokenIntegrityLevel, null_mut(), 0, &mut needed);
        }
        if needed == 0 || needed > 4096 {
            return Err("invalid integrity information".into());
        }
        let mut bytes = vec![0u64; (needed as usize + 7) / 8];
        if unsafe {
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                bytes.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        } == 0
        {
            return Err("cannot read process integrity".into());
        }
        let label = bytes.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
        let sid = unsafe { (*label).Label.Sid };
        if sid.is_null() {
            return Err("invalid integrity SID".into());
        }
        let count = unsafe { *windows_sys::Win32::Security::GetSidSubAuthorityCount(sid) };
        if count == 0 {
            return Err("invalid integrity SID".into());
        }
        Ok(unsafe { *windows_sys::Win32::Security::GetSidSubAuthority(sid, (count - 1) as u32) })
    }
    fn desktop_name(
        desk: windows_sys::Win32::System::StationsAndDesktops::HDESK,
    ) -> Result<String, String> {
        let mut needed = 0u32;
        unsafe {
            GetUserObjectInformationW(desk, UOI_NAME, null_mut(), 0, &mut needed);
        }
        if needed < 2 || needed > 4096 {
            return Err("cannot identify input desktop".into());
        }
        let mut b = vec![0u16; (needed as usize + 1) / 2];
        if unsafe {
            GetUserObjectInformationW(desk, UOI_NAME, b.as_mut_ptr().cast(), needed, &mut needed)
        } == 0
        {
            return Err("cannot read input desktop".into());
        }
        Ok(String::from_utf16_lossy(
            &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())],
        ))
    }
    fn check_desktop(hwnd: HWND) -> Result<(), String> {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let thread = unsafe { GetThreadDesktop(tid) };
        let input = unsafe { OpenInputDesktop(0, 0, 0x0001) };
        if thread.is_null() || input.is_null() {
            return Err("input desktop is unavailable".into());
        }
        let _input = Desktop(input);
        if !desktop_name(input)?.eq_ignore_ascii_case("Default")
            || desktop_name(thread)? != desktop_name(input)?
        {
            return Err("window is not on the input desktop".into());
        }
        Ok(())
    }
    fn forbidden(path: &str, class: &str) -> bool {
        let exe = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path)
            .to_ascii_lowercase();
        let class = class.to_ascii_lowercase();
        const PROTECTED: &[&str] = &[
            "aether.exe",
            "aether-tui.exe",
            "agent-radar.exe",
            "aether",
            "powershell.exe",
            "regedit.exe",
            "taskmgr.exe",
            "mmc.exe",
            "pwsh.exe",
            "cmd.exe",
            "windowsterminal.exe",
            "conhost.exe",
            "wt.exe",
            "explorer.exe",
            "sihost.exe",
            "startmenuexperiencehost.exe",
            "searchhost.exe",
            "lockapp.exe",
            "logonui.exe",
            "winlogon.exe",
            "csrss.exe",
            "services.exe",
            "lsass.exe",
            "dwm.exe",
            "consent.exe",
        ];
        PROTECTED.contains(&exe.as_str())
            || matches!(
                class.as_str(),
                "progman"
                    | "workerw"
                    | "shell_traywnd"
                    | "shell_secondarytraywnd"
                    | "windows.ui.core.corewindow"
            )
            || class == "#32770" && exe == "consent.exe"
    }
    fn inspect(hwnd: HWND, owner: u32) -> Result<Target, String> {
        if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
            return Err("invalid window handle".into());
        }
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0
            || pid == 0
            || pid == owner
            || pid == std::process::id()
        {
            return Err("window process is not eligible".into());
        }
        if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd
            || unsafe { IsWindowVisible(hwnd) } == 0
            || !unsafe { GetParent(hwnd) }.is_null()
            || !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
            || unsafe { GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT) } != 0
        {
            return Err("only an unowned visible top-level window is eligible".into());
        }
        let title = text(hwnd, false)?;
        let class = text(hwnd, true)?;
        let path = process_path(pid)?;
        if title.trim().is_empty() || forbidden(&path, &class) {
            return Err("protected or untitled window is not eligible".into());
        }
        let current_integrity = integrity(std::process::id())?;
        if current_integrity >= 0x3000 || integrity(pid)? > current_integrity {
            return Err("more privileged window is not eligible".into());
        }
        check_desktop(hwnd)?;
        Ok(Target {
            hwnd: hwnd as isize,
            pid,
            path,
            title,
            class,
            created: created(pid)?,
            owner,
        })
    }

    pub(in crate::aether::computer) fn identify(hwnd: isize, owner: u32) -> Result<Target, String> {
        inspect(hwnd as HWND, owner)
    }
    pub(in crate::aether::computer) fn validate(target: &Target) -> Result<(), String> {
        let now = inspect(target.hwnd as HWND, target.owner)?;
        if now.pid != target.pid
            || now.path != target.path
            || now.created != target.created
            || now.title != target.title
            || now.class != target.class
        {
            return Err("window identity changed".into());
        }
        Ok(())
    }

    pub(in crate::aether::computer) fn capture(target: &Target) -> Result<Vec<u8>, String> {
        validate(target)?;
        let hwnd = target.hwnd as HWND;
        let mut rect: RECT = unsafe { zeroed() };
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return Err("cannot measure window".into());
        }
        let sw = rect.right.saturating_sub(rect.left);
        let sh = rect.bottom.saturating_sub(rect.top);
        let Some((dw, dh)) = bounded_dims(sw, sh) else {
            return Err("window dimensions exceed capture bounds".into());
        };
        let mut bmi: BITMAPINFO = unsafe { zeroed() };
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: sw,
            biHeight: -sh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (sw as u64 * sh as u64 * 4) as u32,
            ..unsafe { zeroed() }
        };
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        if dc.is_null() {
            return Err("cannot create memory capture surface".into());
        }
        let _dc = Dc(dc);
        let mut bits = null_mut();
        let bitmap =
            unsafe { CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if bitmap.is_null() || bits.is_null() {
            return Err("cannot allocate bounded capture surface".into());
        }
        let _bitmap = Bitmap(bitmap);
        let prior = unsafe { windows_sys::Win32::Graphics::Gdi::SelectObject(dc, bitmap) };
        if prior.is_null() {
            return Err("cannot select capture surface".into());
        }
        let ok = unsafe { windows_sys::Win32::Storage::Xps::PrintWindow(hwnd, dc, 0) };
        unsafe {
            windows_sys::Win32::Graphics::Gdi::SelectObject(dc, prior);
        }
        if ok == 0 {
            return Err("window capture failed".into());
        }
        validate(target)?;
        let raw =
            unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), sw as usize * sh as usize * 4) };
        let rgb = scale_bgrx_to_rgb(raw, sw as u32, sh as u32, dw, dh)
            .ok_or("capture conversion failed")?;
        if !useful_pixels(&rgb) {
            return Err("window capture is blank".into());
        }
        let mut encoded = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut encoded, dw, dh);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|_| "capture encoding failed")?;
            writer
                .write_image_data(&rgb)
                .map_err(|_| "capture encoding failed")?;
        }
        if encoded.is_empty() || encoded.len() > MAX_PNG_BYTES {
            return Err("encoded window capture exceeds size limit".into());
        }
        Ok(encoded)
    }

    fn key_down(vk: i32) -> bool {
        (unsafe { GetAsyncKeyState(vk) }) < 0
    }
    fn physical_input_held() -> bool {
        [
            VK_LBUTTON,
            VK_RBUTTON,
            VK_MBUTTON,
            VK_XBUTTON1,
            VK_XBUTTON2,
            VK_SHIFT,
            VK_CONTROL,
            VK_MENU,
        ]
        .iter()
        .any(|k| key_down(*k as i32))
    }
    pub(in crate::aether::computer) fn click(
        target: &Target,
        x: i32,
        y: i32,
    ) -> Result<(), String> {
        validate(target)?;
        let hwnd = target.hwnd as HWND;
        let foreground = unsafe { GetForegroundWindow() };
        let mut foreground_pid = 0;
        unsafe {
            GetWindowThreadProcessId(foreground, &mut foreground_pid);
        }
        if foreground != hwnd || foreground_pid != target.pid || physical_input_held() {
            return Err("click cancelled: foreground or physical input changed".into());
        }
        let mut client: RECT = unsafe { zeroed() };
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) }
            == 0
            || x < 0
            || y < 0
            || x >= client.right
            || y >= client.bottom
        {
            return Err("click coordinates are outside the client area".into());
        }
        let mut point = POINT { x, y };
        if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
            return Err("cannot resolve client coordinates".into());
        }
        let mut cursor: POINT = unsafe { zeroed() };
        if unsafe { GetCursorPos(&mut cursor) } == 0 || cursor.x != point.x || cursor.y != point.y {
            return Err("click cancelled: position the pointer on the confirmed target".into());
        }
        let under = unsafe { WindowFromPoint(point) };
        if under.is_null() || unsafe { GetAncestor(under, GA_ROOT) } != hwnd {
            return Err("click cancelled: target is not under the pointer".into());
        }
        validate(target)?;
        if unsafe { GetForegroundWindow() } != hwnd || physical_input_held() {
            return Err("click cancelled: user input took control".into());
        }
        let mut latest_cursor: POINT = unsafe { zeroed() };
        let cursor_ok = unsafe { GetCursorPos(&mut latest_cursor) } != 0;
        let latest_under = if cursor_ok {
            unsafe { WindowFromPoint(latest_cursor) }
        } else {
            null_mut()
        };
        if !cursor_ok
            || latest_cursor.x != point.x
            || latest_cursor.y != point.y
            || latest_under.is_null()
            || unsafe { GetAncestor(latest_under, GA_ROOT) } != hwnd
        {
            return Err("click cancelled: pointer moved away from the target".into());
        }
        // This is a single left-button edge pair; no cursor movement, keyboard input, or focus stealing.
        let mut down: INPUT = unsafe { zeroed() };
        down.r#type = INPUT_MOUSE;
        down.Anonymous = INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_LEFTDOWN,
                time: 0,
                dwExtraInfo: 0,
            },
        };
        let mut up = down;
        up.Anonymous = INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_LEFTUP,
                time: 0,
                dwExtraInfo: 0,
            },
        };
        let events = [down, up];
        let sent = unsafe {
            SendInput(
                events.len() as u32,
                events.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        if sent != events.len() as u32 {
            if sent > 0 {
                // Best-effort unconditional release after a partial batch injected down.
                let _ = unsafe { SendInput(1, &up, size_of::<INPUT>() as i32) };
            }
            return Err("click input was rejected or only partially delivered".into());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(super) use native::{capture, click, identify, validate};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_are_bounded_and_aspect_preserving() {
        assert_eq!(bounded_dims(1920, 1080), Some((1280, 720)));
        assert_eq!(bounded_dims(640, 480), Some((640, 480)));
        assert_eq!(bounded_dims(0, 20), None);
        assert_eq!(bounded_dims(20_000, 20), None);
    }

    #[test]
    fn conversion_flips_bgr_to_rgb_and_scales_nearest_neighbor() {
        let src = [3, 2, 1, 0, 6, 5, 4, 0];
        assert_eq!(scale_bgrx_to_rgb(&src, 2, 1, 1, 1), Some(vec![1, 2, 3]));
        assert_eq!(
            scale_bgrx_to_rgb(&src, 2, 1, 2, 1),
            Some(vec![1, 2, 3, 4, 5, 6])
        );
        assert_eq!(scale_bgrx_to_rgb(&src[..4], 2, 1, 1, 1), None);
    }

    #[test]
    fn blank_and_black_image_rejection_is_deterministic() {
        assert!(!useful_pixels(&[]));
        assert!(!useful_pixels(&[0; 300]));
        assert!(useful_pixels(&[0, 0, 0, 200, 100, 40]));
    }
}
