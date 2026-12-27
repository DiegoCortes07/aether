//! What tells the user that something else is moving their mouse: a thin border and a small bar. It never takes a click or the
//! focus, and the model never sees it.
//!
//! Five small windows, four strips and the bar: a single one over the whole monitor would make Windows blend a full screen of
//! pixels with everything that moves under it.
use super::element::plain;
use crate::{Hud, Monitor, Rect};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush, GetTextExtentPoint32W, GetTextMetricsW, SelectObject, SetBkMode, SetTextColor,
    TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS,
    HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PostThreadMessageW, RegisterClassExW, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    UpdateLayeredWindow, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WM_APP, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

// ---- What it says -----------------------------------------------------------------------------------------------------------

const BLUE: u32 = 0x4f8ef7;
const AMBER: u32 = 0xf2a93b;
const GREY: u32 = 0x8a93a0;
const BACK: u32 = 0x16181d;
const WORDS: u32 = 0xf3f5f8;
const HINT: u32 = 0x9ba4b0;

/// `lead` and `tail` are always whole; `body` is what is cut when there is no room.
#[derive(Debug, PartialEq, Eq)]
struct Says { lead: &'static str, body: String, tail: &'static str, hint: &'static str, tone: u32 }

fn says(hud: &Hud) -> Option<Says> {
    let stop = "Esc Esc detiene";
    let fixed = |lead, tone| Says { lead, body: String::new(), tail: "", hint: stop, tone };
    Some(match hud {
        Hud::Hidden => return None,
        Hud::Idle => fixed("Aether listo", GREY),
        Hud::Listening => fixed("Te escucho", BLUE),
        Hud::Paused => fixed("En pausa: tienes tú el control", AMBER),
        Hud::Acting(what) => match plain(what, 200) {
            what if what.is_empty() => fixed("Aether", BLUE),
            what => Says { lead: "Aether · ", body: what, tail: "", hint: stop, tone: BLUE },
        },
        Hud::Review(what) => Says { lead: "¿", body: plain(what, 300), tail: "?", hint: "Ctrl+Alt+Enter sí · Esc no", tone: AMBER },
    })
}

/// As much of `text` as fits in `room`, ending in an ellipsis when something was left out.
fn cut(text: &str, room: i32, width: &dyn Fn(&str) -> i32) -> String {
    if width(text) <= room { return text.to_owned(); }
    let shorter = |end: usize| format!("{}…", text[..end].trim_end());
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let fit = ends.partition_point(|&end| width(&shorter(end)) <= room);
    shorter(fit.checked_sub(1).map_or(0, |last| ends[last]))
}

// ---- Where it goes ----------------------------------------------------------------------------------------------------------

/// In physical pixels for one scale.
struct Sizes { edge: i32, top: i32, height: i32, pad: i32, dot: i32, gap: i32, font: i32 }

impl Sizes {
    fn of(monitor: &Monitor) -> Self {
        let px = |at_100: i32| (at_100 * i32::from(monitor.scale_percent.max(100)) + 50) / 100;
        Self { edge: px(3), top: px(10), height: px(34), pad: px(15), dot: px(8), gap: px(10), font: px(14) }
    }
    fn words(&self) -> i32 { self.pad + self.dot + self.gap }
    /// Everything but the words.
    fn around(&self, hint: i32) -> i32 { self.words() + 2 * self.gap + hint + self.pad }
}

/// Top, bottom, left and right, without going twice over the corners.
fn strips(m: Rect, edge: i32) -> [Rect; 4] {
    let inner = Rect { left: m.left, top: m.top + edge, right: m.right, bottom: m.bottom - edge };
    [Rect { bottom: inner.top, ..m }, Rect { top: inner.bottom, ..m }, Rect { right: m.left + edge, ..inner }, Rect { left: m.right - edge, ..inner }]
}

fn bar(m: Rect, width: i32, sizes: &Sizes) -> Rect {
    let (left, top) = (m.left + (m.width() - width) / 2, m.top + sizes.edge + sizes.top);
    Rect { left, top, right: left + width, bottom: top + sizes.height }
}

/// A question has to be read whole before it is answered, so it may take more of the screen.
fn widest(monitor: Rect, hud: &Hud) -> i32 { monitor.width() * if matches!(hud, Hud::Review(_)) { 9 } else { 6 } / 10 }

// ---- How it is drawn --------------------------------------------------------------------------------------------------------

/// How much of the pixel at `x`, `y` is inside a box with round corners.
fn inside(x: usize, y: usize, left: f32, top: f32, width: f32, height: f32, radius: f32) -> f32 {
    let from_edge = |at: usize, start: f32, size: f32| (at as f32 + 0.5 - start - size / 2.0).abs() - (size / 2.0 - radius);
    let (dx, dy) = (from_edge(x, left, width), from_edge(y, top, height));
    let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

/// `colour` over a premultiplied pixel, as opaque as `amount`. The order is that of the bitmap: blue, green, red, alpha.
fn over(under: [f32; 4], colour: u32, amount: f32) -> [f32; 4] {
    let [blue, green, red, _] = colour.to_le_bytes();
    let top = [blue, green, red, 255];
    std::array::from_fn(|i| f32::from(top[i]) * amount + under[i] * (1.0 - amount))
}

fn pack(pixel: [f32; 4]) -> u32 { u32::from_le_bytes(pixel.map(|v| v.round() as u8)) }

/// Turns the bitmap where GDI wrote the words in white over black into the finished bar. GDI leaves the alpha of what it writes
/// at zero, so its pixels only say how much ink there is, and the colours and the alpha are put here. From `hint` on, the words
/// are the hint.
fn finish(pixels: &mut [u32], stride: usize, width: i32, hint: i32, sizes: &Sizes, tone: u32) {
    let (w, h, dot) = (width as f32, sizes.height as f32, sizes.dot as f32);
    let line = (sizes.edge as f32 / 2.0).max(1.0);
    for (y, row) in pixels.chunks_exact_mut(stride).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate().take(width as usize) {
            let ink = (*pixel & 0xff) as f32 / 255.0;
            let shape = inside(x, y, 0.0, 0.0, w, h, h / 2.0);
            let core = inside(x, y, line, line, w - 2.0 * line, h - 2.0 * line, h / 2.0 - line);
            let mut p = over([0.0; 4], BACK, 0.95 * shape);
            p = over(p, tone, 0.6 * (shape - core).max(0.0));
            p = over(p, tone, inside(x, y, sizes.pad as f32, (h - dot) / 2.0, dot, dot, dot / 2.0));
            *pixel = pack(over(p, if (x as i32) < hint { WORDS } else { HINT }, ink * core));
        }
    }
}

/// A 32-bit bitmap, top row first, selected in a device context of its own.
struct Canvas { dc: HDC, bitmap: HBITMAP, before: HGDIOBJ, bits: *mut u32, width: i32, height: i32 }

impl Canvas {
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 { return None; }
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() { return None; }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() { DeleteDC(dc); return None; }
            Some(Self { dc, bitmap, before: SelectObject(dc, bitmap), bits: bits.cast(), width, height })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            // GDI may still be writing.
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) { unsafe { SelectObject(self.dc, self.before); DeleteObject(self.bitmap); DeleteDC(self.dc); } }
}

struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) { unsafe { DeleteObject(self.0); } }
}

/// A console approval must show every character, not a shortened or normalized paraphrase.
pub(crate) fn review_fits(question: String, monitor: &Monitor) -> bool {
    if plain(&question, 300) != question { return false; }
    draw_bar(&Hud::Review(question), monitor).is_some_and(|(_, _, complete)| complete)
}

/// The finished bar, where it goes and whether all the words fit. The bitmap can be wider than the bar.
fn draw_bar(hud: &Hud, monitor: &Monitor) -> Option<(Canvas, Rect, bool)> {
    let says = says(hud)?;
    let sizes = Sizes::of(monitor);
    let most = widest(monitor.rect, hud);
    let mut canvas = Canvas::new(most, sizes.height)?;
    let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    // Grey smoothing: the coloured one (ClearType) needs to know what is behind, and here nobody does.
    let font = Font(unsafe {
        CreateFontW(-sizes.font, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, face.as_ptr())
    });
    if font.0.is_null() { return None; }
    let dc = canvas.dc;
    let before = unsafe { SelectObject(dc, font.0) };
    let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let measure = |text: &str| {
        let (text, mut size) = (wide(text), SIZE::default());
        unsafe { GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size) };
        size.cx
    };
    let room = most - sizes.around(measure(says.hint)) - measure(says.lead) - measure(says.tail);
    let body = cut(&says.body, room, &measure);
    let complete = body == says.body && measure(&body) > 0;
    let words = format!("{}{body}{}", says.lead, says.tail);
    let hint = sizes.words() + measure(&words) + 2 * sizes.gap;
    let width = (hint + measure(says.hint) + sizes.pad).min(most);
    unsafe {
        let mut metrics = TEXTMETRICW::default();
        GetTextMetricsW(dc, &mut metrics);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0xffffff);
        for (x, text) in [(sizes.words(), wide(&words)), (hint, wide(says.hint))] {
            TextOutW(dc, x, (sizes.height - metrics.tmHeight) / 2, text.as_ptr(), text.len() as i32);
        }
        SelectObject(dc, before);
    }
    finish(canvas.pixels(), most as usize, width, hint - sizes.gap, &sizes, says.tone);
    Some((canvas, bar(monitor.rect, width, &sizes), complete))
}

// ---- The windows ------------------------------------------------------------------------------------------------------------

/// Belongs to the thread that made it, and only that one can destroy it.
struct Pane(HWND);

impl Pane {
    fn new() -> Option<Self> {
        let class: Vec<u16> = "AetherDesktopBar\0".encode_utf16().collect();
        unsafe {
            let instance = GetModuleHandleW(null());
            let kind = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(DefWindowProcW), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() };
            if RegisterClassExW(&kind) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS { return None; }
            // Layered and transparent together let every click through to the window behind.
            let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            let hwnd = CreateWindowExW(style, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
            (!hwnd.is_null()).then_some(Self(hwnd))
        }
    }

    /// Puts the picture on screen, above everything.
    fn show(&self, canvas: &Canvas, at: Rect) -> bool {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (place, size, from) = (POINT { x: at.left, y: at.top }, SIZE { cx: at.width(), cy: at.height() }, POINT { x: 0, y: 0 });
        unsafe {
            UpdateLayeredWindow(self.0, null_mut(), &place, &size, canvas.dc, &from, 0, &blend, ULW_ALPHA) != 0
                && SetWindowPos(self.0, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) != 0
        }
    }

    fn hide(&self) { unsafe { ShowWindow(self.0, SW_HIDE); } }
}

impl Drop for Pane {
    fn drop(&mut self) { unsafe { DestroyWindow(self.0); } }
}

struct Panes { edges: [Pane; 4], bar: Pane, border: Option<(Monitor, u32)> }

impl Panes {
    fn new() -> Option<Self> { Some(Self { edges: [Pane::new()?, Pane::new()?, Pane::new()?, Pane::new()?], bar: Pane::new()?, border: None }) }

    fn hide_from_capture(&self) -> bool {
        // Counted, so that all of them are tried also after one that fails.
        let seen = self.edges.iter().chain([&self.bar]).filter(|pane| unsafe { SetWindowDisplayAffinity(pane.0, WDA_EXCLUDEFROMCAPTURE) } == 0).count();
        seen == 0
    }

    fn hide(&mut self) {
        self.bar.hide();
        for edge in &self.edges { edge.hide(); }
        self.border = None;
    }

    fn show(&mut self, hud: &Hud, monitor: &Monitor) -> Option<()> {
        let tone = says(hud)?.tone;
        // While it acts the words change with every act and the border does not.
        if self.border != Some((*monitor, tone)) {
            for (edge, at) in self.edges.iter().zip(strips(monitor.rect, Sizes::of(monitor).edge)) {
                let mut canvas = Canvas::new(at.width(), at.height())?;
                canvas.pixels().fill(pack(over([0.0; 4], tone, 0.9)));
                if !edge.show(&canvas, at) { return None; }
            }
            self.border = Some((*monitor, tone));
        }
        let (canvas, at, _) = draw_bar(hud, monitor)?;
        self.bar.show(&canvas, at).then_some(())
    }
}

const WAKE: u32 = WM_APP + 1;
type Order = (Hud, Monitor);

fn run(orders: &Receiver<Order>, ready: &Sender<Option<(u32, bool)>>) {
    // Before any window exists: the sizes given to them are physical pixels.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let Some(mut panes) = Panes::new() else { let _ = ready.send(None); return };
    let _ = ready.send(Some((unsafe { GetCurrentThreadId() }, panes.hide_from_capture())));
    let mut shown: Option<Order> = None;
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if !message.hwnd.is_null() || message.message != WAKE { unsafe { DispatchMessageW(&message) }; continue; }
        // Only the last order counts: the ones before it are already the past.
        let mut last = None;
        loop {
            match orders.try_recv() {
                Ok(order) => last = Some(order),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let Some((hud, monitor)) = last else { continue };
        if hud == Hud::Hidden { panes.hide(); shown = None; continue; }
        let order = Some((hud, monitor));
        if order == shown { continue; }
        // What could not be drawn is tried again with the next order, even if it is the same one.
        shown = order.filter(|(hud, monitor)| panes.show(hud, monitor).is_some());
    }
}

pub struct Bar { orders: Option<Sender<Order>>, thread: u32, hidden: bool, worker: Option<JoinHandle<()>> }

impl Bar {
    /// A thread with the windows, for as long as this lives. Nothing is on screen until `show`.
    pub fn start() -> Result<Self, String> {
        const FAILED: &str = "No se pudo crear el aviso en pantalla.";
        let (orders, inbox) = channel();
        let (ready, is_ready) = channel();
        let worker = std::thread::Builder::new().name("aether-bar".into()).spawn(move || run(&inbox, &ready)).map_err(|_| FAILED)?;
        let (thread, hidden) = is_ready.recv_timeout(Duration::from_secs(5)).ok().flatten().ok_or(FAILED)?;
        Ok(Self { orders: Some(orders), thread, hidden, worker: Some(worker) })
    }

    pub fn show(&self, hud: &Hud, monitor: &Monitor) {
        if let Some(orders) = &self.orders { let _ = orders.send((hud.clone(), *monitor)); }
        self.wake();
    }

    /// Whether Windows keeps the bar and the border out of every capture of the screen. When it does not, they have to be hidden
    /// while the screen is copied, or the model sees them.
    pub fn hidden_from_capture(&self) -> bool { self.hidden }

    fn wake(&self) { unsafe { PostThreadMessageW(self.thread, WAKE, 0, 0); } }
}

impl Drop for Bar {
    /// When this returns nothing is left on screen.
    fn drop(&mut self) {
        self.orders = None;
        self.wake();
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};

    const FULL_HD: Monitor = Monitor { index: 0, rect: Rect { left: 0, top: 0, right: 1920, bottom: 1080 }, primary: true, scale_percent: 100 };

    fn line(hud: Hud) -> String { says(&hud).map(|s| format!("{}{}{} | {}", s.lead, s.body, s.tail, s.hint)).unwrap_or_default() }

    #[test]
    fn each_state_has_its_words() {
        assert_eq!(line(Hud::Hidden), "");
        assert_eq!(line(Hud::Idle), "Aether listo | Esc Esc detiene");
        assert_eq!(line(Hud::Acting("abrir Word".into())), "Aether · abrir Word | Esc Esc detiene");
        assert_eq!(line(Hud::Acting(" ".into())), "Aether | Esc Esc detiene");
        assert_eq!(line(Hud::Paused), "En pausa: tienes tú el control | Esc Esc detiene");
        assert_eq!(line(Hud::Listening), "Te escucho | Esc Esc detiene");
        assert_eq!(line(Hud::Review("pulsar «Enviar» en WhatsApp".into())), "¿pulsar «Enviar» en WhatsApp? | Ctrl+Alt+Enter sí · Esc no");
    }

    #[test]
    fn a_title_cannot_break_or_disguise_the_question() {
        assert_eq!(line(Hud::Review("borrar\n\u{202e}«todo»\u{200b}".into())), "¿borrar «todo»? | Ctrl+Alt+Enter sí · Esc no");
    }

    #[test]
    fn the_colour_says_whose_turn_it_is() {
        let tone = |hud| says(&hud).unwrap().tone;
        assert_eq!((tone(Hud::Acting("x".into())), tone(Hud::Review("x".into())), tone(Hud::Paused), tone(Hud::Idle)), (BLUE, AMBER, AMBER, GREY));
    }

    #[test]
    fn long_text_ends_in_an_ellipsis_and_never_passes_the_room() {
        let width = |text: &str| text.chars().count() as i32 * 10;
        assert_eq!(cut("abrir Word", 100, &width), "abrir Word");
        assert_eq!(cut("abrir Word", 90, &width), "abrir Wo…");
        assert_eq!(cut("abrir Word", 70, &width), "abrir…", "no space before the ellipsis");
        assert_eq!(cut("ñandú", 30, &width), "ña…");
        assert_eq!((cut("abrir", 10, &width), cut("abrir", 0, &width), cut("", 0, &width)), ("…".into(), "…".into(), String::new()));
        for room in 1..12 { assert!(width(&cut("abrir Word ya", room * 10, &width)) <= room * 10); }
    }

    #[test]
    fn the_border_goes_around_the_monitor_without_overlapping() {
        let monitor = Rect { left: -1920, top: 100, right: 0, bottom: 1180 };
        let edges = strips(monitor, 3);
        let area: i32 = edges.iter().map(|e| e.width() * e.height()).sum();
        assert_eq!(area, 1920 * 1080 - 1914 * 1074);
        for (i, a) in edges.iter().enumerate() {
            assert!(a.left >= monitor.left && a.right <= monitor.right && a.top >= monitor.top && a.bottom <= monitor.bottom);
            for b in &edges[i + 1..] { assert!(a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top); }
        }
    }

    #[test]
    fn the_bar_is_centred_at_the_top_and_grows_with_the_scale() {
        let at = |scale_percent| {
            let monitor = Monitor { rect: Rect { left: 1920, top: 0, right: 5760, bottom: 2160 }, scale_percent, ..FULL_HD };
            bar(monitor.rect, 400, &Sizes::of(&monitor))
        };
        assert_eq!(at(100), Rect { left: 3640, top: 13, right: 4040, bottom: 47 });
        assert_eq!(at(200), Rect { left: 3640, top: 26, right: 4040, bottom: 94 });
    }

    #[test]
    fn the_drawing_has_its_own_alpha_and_clear_corners() {
        let sizes = Sizes::of(&FULL_HD);
        let (width, height) = (200usize, sizes.height as usize);
        let mut pixels = vec![0u32; (width + 40) * height];
        let middle = height / 2 * (width + 40);
        pixels[middle + 60] = 0x00ff_ffff; // White without alpha, as GDI leaves it.
        pixels[middle + 150] = 0x00ff_ffff;
        finish(&mut pixels, width + 40, width as i32, 120, &sizes, BLUE);
        assert_eq!((pixels[0], pixels[width - 1], pixels[middle + width + 5]), (0, 0, 0), "the corners, and what is beyond the bar");
        assert_eq!((pixels[middle + 60], pixels[middle + 150]), (0xff00_0000 | WORDS, 0xff00_0000 | HINT));
        assert_eq!(pixels[middle + sizes.pad as usize + 4], 0xff00_0000 | BLUE, "the dot");
        assert_eq!(pixels[middle + 100] >> 24, 242, "the background lets a little through");
        for pixel in pixels { let [b, g, r, a] = pixel.to_le_bytes(); assert!(b <= a && g <= a && r <= a, "premultiplied"); }
    }

    #[test]
    fn a_command_must_fit_in_full_and_without_invisible_changes() {
        assert!(review_fits("escribir y ejecutar en la consola «dir»".into(), &FULL_HD));
        assert!(!review_fits("escribir y ejecutar en la consola «echo  dos espacios»".into(), &FULL_HD));
        assert!(!review_fits("W".repeat(250), &FULL_HD));
    }

    #[test]
    fn a_long_task_stays_inside_the_monitor_at_any_scale() {
        for (right, scale_percent) in [(1920, 100), (1366, 125), (3840, 200), (800, 200)] {
            let monitor = Monitor { rect: Rect { right, ..FULL_HD.rect }, scale_percent, ..FULL_HD };
            for hud in [Hud::Acting("muy largo ".repeat(40)), Hud::Review("muy largo ".repeat(40)), Hud::Idle] {
                let (canvas, at, _) = draw_bar(&hud, &monitor).unwrap();
                assert!(at.left >= 0 && at.right <= right && at.width() <= canvas.width && at.height() == canvas.height, "{hud:?} {right}");
            }
        }
    }

    unsafe extern "system" fn list(hwnd: HWND, found: LPARAM) -> i32 { (*(found as *mut Vec<HWND>)).push(hwnd); 1 }
    fn windows_of(thread: u32) -> Vec<HWND> {
        let mut found: Vec<HWND> = Vec::new();
        unsafe { EnumThreadWindows(thread, Some(list), &raw mut found as LPARAM) };
        found
    }

    #[test]
    fn nothing_is_on_screen_until_it_is_asked_for_and_nothing_is_left_behind() {
        let bar = Bar::start().unwrap();
        let (thread, windows) = (bar.thread, windows_of(bar.thread));
        assert!(windows.len() >= 5 && windows.iter().all(|&w| unsafe { IsWindowVisible(w) } == 0));
        bar.show(&Hud::Hidden, &FULL_HD);
        drop(bar);
        assert!(windows_of(thread).is_empty());
    }

    #[test]
    #[ignore = "shows the bar and the border on the main monitor for some seconds"]
    fn every_state_is_shown_without_taking_the_focus_or_the_clicks() {
        use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetSystemMetrics, WindowFromPoint, SM_CXSCREEN, SM_CYSCREEN};
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let (right, bottom, dpi) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), GetDpiForSystem()) };
        let monitor = Monitor { rect: Rect { left: 0, top: 0, right, bottom }, scale_percent: (dpi * 100 / 96) as u16, ..FULL_HD };
        let front = unsafe { GetForegroundWindow() };
        let bar = Bar::start().unwrap();
        assert!(bar.hidden_from_capture());
        let ours = windows_of(bar.thread);
        let visible = || ours.iter().filter(|&&w| unsafe { IsWindowVisible(w) } != 0).count();
        for hud in [
            Hud::Idle, Hud::Listening, Hud::Acting("abrir la calculadora".into()), Hud::Acting("escribir un texto muy largo ".repeat(12)), Hud::Paused,
            Hud::Review("pulsar «Enviar» en WhatsApp".into()),
        ] {
            bar.show(&hud, &monitor);
            std::thread::sleep(Duration::from_millis(1500));
            assert_eq!(visible(), 5, "{hud:?}");
            for at in [POINT { x: right / 2, y: 13 * dpi as i32 / 96 + 10 }, POINT { x: 1, y: bottom / 2 }] {
                assert!(!ours.contains(&unsafe { WindowFromPoint(at) }), "a click would land on the bar");
            }
        }
        assert_eq!(unsafe { GetForegroundWindow() }, front);
        bar.show(&Hud::Hidden, &monitor);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(visible(), 0);
    }
}
