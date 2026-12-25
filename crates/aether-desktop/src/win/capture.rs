//! The eyes: a copy of a monitor in a few milliseconds.
//!
//! Desktop Duplication says what changed and hands it over from the graphics card; windows-sys has neither DXGI nor D3D11, so
//! the few methods needed are called through their place in the interface, as the Windows SDK 10.0.26100 headers have them.
//! Whatever it cannot do (a rotated monitor, a remote session, a card that does not drive the monitor) goes through GDI.
use crate::diff::{self, Thumb};
use crate::{Monitor, Rect};
use jpeg_encoder::{ColorType, Encoder};
use std::ffi::c_void;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};
use std::{mem, ptr, slice};
use windows_sys::core::{BOOL, GUID};
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, SRCCOPY,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

const IID_FACTORY1: GUID = GUID::from_u128(0x770aae78_f26f_4dba_a829_253c83d1b387);
const IID_OUTPUT1: GUID = GUID::from_u128(0x00cddea8_939b_4b83_a340_a685226666cc);
const IID_TEXTURE2D: GUID = GUID::from_u128(0x6f15aaf2_d208_4e89_9ab4_489535d34f9c);

const RELEASE: usize = 2;
const QUERY_INTERFACE: usize = 0;
const FACTORY1_ENUM_ADAPTERS1: usize = 12;
const ADAPTER_ENUM_OUTPUTS: usize = 7;
const OUTPUT_GET_DESC: usize = 7;
const OUTPUT1_DUPLICATE_OUTPUT: usize = 22;
const DUPLICATION_ACQUIRE_NEXT_FRAME: usize = 8;
const DUPLICATION_GET_FRAME_DIRTY_RECTS: usize = 9;
const DUPLICATION_GET_FRAME_MOVE_RECTS: usize = 10;
const DUPLICATION_RELEASE_FRAME: usize = 14;
const DEVICE_CREATE_TEXTURE2D: usize = 5;
const CONTEXT_MAP: usize = 14;
const CONTEXT_UNMAP: usize = 15;
const CONTEXT_COPY_SUBRESOURCE_REGION: usize = 46;
const CONTEXT_COPY_RESOURCE: usize = 47;
const TEXTURE2D_GET_DESC: usize = 10;

const D3D_DRIVER_TYPE_UNKNOWN: i32 = 0;
const D3D11_SDK_VERSION: u32 = 7;
const D3D11_USAGE_STAGING: u32 = 3;
const D3D11_CPU_ACCESS_READ: u32 = 0x20000;
const D3D11_MAP_READ: u32 = 1;
const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
const DXGI_MODE_ROTATION_IDENTITY: u32 = 1;
const DXGI_ERROR_UNSUPPORTED: i32 = 0x887a0004_u32 as i32;
const DXGI_ERROR_WAIT_TIMEOUT: i32 = 0x887a0027_u32 as i32;
const E_POINTER: i32 = 0x80004003_u32 as i32;

/// How long the first picture of a duplication may take. After it nothing is waited for: no news means that the last one is good.
const FIRST_PICTURE_MS: u32 = 50;
/// How long GDI covers for a duplication that could not be opened, as while an elevation prompt is on screen. Every failure
/// doubles it up to the longest: opening one takes a fifth of a second, which nobody should feel again and again.
const RETRY: Duration = Duration::from_secs(3);
const LONGEST_RETRY: Duration = Duration::from_secs(60);

#[link(name = "dxgi")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const GUID, factory: *mut *mut c_void) -> i32;
}
#[link(name = "d3d11")]
unsafe extern "system" {
    fn D3D11CreateDevice(adapter: *mut c_void, driver: i32, software: *mut c_void, flags: u32, levels: *const i32, level_count: u32, sdk: u32, device: *mut *mut c_void, level: *mut i32, context: *mut *mut c_void) -> i32;
}

#[repr(C)]
struct OutputDesc { name: [u16; 32], rect: RECT, attached: BOOL, rotation: u32, monitor: HMONITOR }

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TextureDesc { width: u32, height: u32, mip_levels: u32, array_size: u32, format: u32, samples: u32, sample_quality: u32, usage: u32, bind: u32, cpu_access: u32, misc: u32 }

#[repr(C)]
#[derive(Default)]
struct FrameInfo {
    /// Zero when only the pointer moved.
    last_present: i64,
    last_mouse: i64,
    accumulated: u32,
    coalesced: BOOL,
    protected: BOOL,
    pointer: POINT,
    pointer_visible: BOOL,
    metadata_size: u32,
    pointer_shape_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MoveRect { from: POINT, to: RECT }

#[repr(C)]
struct Mapped { data: *mut u8, row_pitch: u32, depth_pitch: u32 }

#[repr(C)]
struct Region3d { left: u32, top: u32, front: u32, right: u32, bottom: u32, back: u32 }

/// An owned COM reference.
struct Com(*mut c_void);

impl Com {
    /// What a method returned through its last argument.
    fn new(hr: i32, raw: *mut c_void) -> Result<Self, i32> {
        if hr < 0 { Err(hr) } else if raw.is_null() { Err(E_POINTER) } else { Ok(Self(raw)) }
    }
    /// # Safety
    /// `index` is a method of this interface and `F` its signature, with the interface itself as the first argument.
    unsafe fn method<F: Copy>(&self, index: usize) -> F { mem::transmute_copy(&*(*(self.0 as *const *const *const c_void)).add(index)) }
    fn query(&self, iid: &GUID) -> Result<Self, i32> {
        let mut raw = ptr::null_mut();
        // SAFETY: IUnknown::QueryInterface, which every interface begins with.
        let hr = unsafe { self.method::<unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32>(QUERY_INTERFACE)(self.0, iid, &mut raw) };
        Self::new(hr, raw)
    }
    /// The `n`th child of a factory or an adapter.
    fn child(&self, index: usize, n: u32) -> Result<Self, i32> {
        let mut raw = ptr::null_mut();
        // SAFETY: only called for EnumAdapters1 and EnumOutputs, which share this signature.
        let hr = unsafe { self.method::<unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32>(index)(self.0, n, &mut raw) };
        Self::new(hr, raw)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release of a reference that is ours and is not used again.
        unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(RELEASE)(self.0) };
    }
}

fn rect(r: RECT) -> Rect { Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom } }

/// The monitors, the primary first and the others from left to right: `index` is the place in this list.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(handle: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: the vector below, which outlives the enumeration.
        unsafe { (*(list as *mut Vec<HMONITOR>)).push(handle) };
        1
    }
    let mut handles: Vec<HMONITOR> = vec![];
    // SAFETY: the callback only runs during the call.
    unsafe { EnumDisplayMonitors(ptr::null_mut(), ptr::null(), Some(add), &raw mut handles as LPARAM) };
    let mut monitors: Vec<Monitor> = handles.into_iter().filter_map(|handle| {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `cbSize` says which structure this is.
        if unsafe { GetMonitorInfoW(handle, &mut info) } == 0 { return None; }
        let (mut dpi, mut dpi_y) = (96, 96);
        // SAFETY: two numbers to write to. When it fails they stay at 100 %.
        unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) };
        Some(Monitor { index: 0, rect: rect(info.rcMonitor), primary: info.dwFlags & MONITORINFOF_PRIMARY != 0, scale_percent: (dpi * 100 / 96) as u16 })
    }).collect();
    monitors.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    for (index, monitor) in monitors.iter_mut().enumerate() { monitor.index = index as u8; }
    monitors
}

/// Changes with the number, place, size or scale of the monitors.
pub fn layout(monitors: &[Monitor]) -> u64 {
    let mut hash = DefaultHasher::new();
    for m in monitors { (m.index, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom, m.primary, m.scale_percent).hash(&mut hash); }
    // It may travel as JSON through a client that keeps numbers as floating point: those are exact up to 53 bits.
    hash.finish() >> 11
}

/// The last picture taken of one monitor, 32-bit BGRX, top row first.
pub struct Shot { pub rect: Rect, pub width: usize, pub height: usize, pub stride: usize, pub bgrx: Vec<u8> }

impl Shot {
    /// Copies `part` from rows of `pitch` bytes that show the whole monitor.
    ///
    /// # Safety
    /// `part` is inside the picture and `data` holds all its rows.
    unsafe fn copy(&mut self, data: *const u8, pitch: usize, part: RECT) {
        let (left, length) = (part.left as usize * 4, (part.right - part.left) as usize * 4);
        for row in part.top as usize..part.bottom as usize {
            let start = row * self.stride + left;
            self.bgrx[start..start + length].copy_from_slice(slice::from_raw_parts(data.add(row * pitch + left), length));
        }
    }
}

/// Why there is no duplication.
enum Miss {
    /// Not as this monitor is set up.
    Never,
    /// Not now.
    Later,
}

impl From<i32> for Miss {
    fn from(hr: i32) -> Self { if hr == DXGI_ERROR_UNSUPPORTED { Self::Never } else { Self::Later } }
}

/// One monitor as the graphics card shows it, for as long as this lives. The fields are released in this order.
struct Duplicate {
    /// None only after Windows refused another one: Err was returned and this is about to be dropped.
    frames: Option<Com>,
    /// The copy the processor can read. It keeps the whole picture, so that only what changed has to be copied.
    staging: Com,
    context: Com,
    output: Com,
    device: Com,
    width: u32,
    height: u32,
    /// The next picture is the first one: none of `staging` is good yet.
    first: bool,
}

/// A picture on loan: the next one only comes after this one is given back.
struct Loan<'a>(&'a Com);
impl Drop for Loan<'_> {
    fn drop(&mut self) {
        // SAFETY: IDXGIOutputDuplication::ReleaseFrame of a frame that was acquired.
        unsafe { self.0.method::<unsafe extern "system" fn(*mut c_void) -> i32>(DUPLICATION_RELEASE_FRAME)(self.0 .0) };
    }
}

fn duplicate(output: &Com, device: &Com) -> Result<Com, i32> {
    let mut raw = ptr::null_mut();
    // SAFETY: IDXGIOutput1::DuplicateOutput, with the device of the card that drives the output.
    let hr = unsafe { output.method::<unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32>(OUTPUT1_DUPLICATE_OUTPUT)(output.0, device.0, &mut raw) };
    Com::new(hr, raw)
}

impl Duplicate {
    fn open(wanted: Rect) -> Result<Self, Miss> {
        let mut raw = ptr::null_mut();
        // SAFETY: the interface asked for is the one its methods are called on.
        let factory = Com::new(unsafe { CreateDXGIFactory1(&IID_FACTORY1, &mut raw) }, raw)?;
        let mut adapters = 0..;
        while let Some(adapter) = adapters.next().and_then(|n| factory.child(FACTORY1_ENUM_ADAPTERS1, n).ok()) {
            let mut outputs = 0..;
            while let Some(output) = outputs.next().and_then(|n| adapter.child(ADAPTER_ENUM_OUTPUTS, n).ok()) {
                let mut desc = OutputDesc { name: [0; 32], rect: RECT::default(), attached: 0, rotation: 0, monitor: ptr::null_mut() };
                // SAFETY: IDXGIOutput::GetDesc.
                let hr = unsafe { output.method::<unsafe extern "system" fn(*mut c_void, *mut OutputDesc) -> i32>(OUTPUT_GET_DESC)(output.0, &mut desc) };
                if hr < 0 || desc.attached == 0 || rect(desc.rect) != wanted { continue; }
                // The picture comes as the panel has it, not as the user sees it. GDI turns it.
                if desc.rotation > DXGI_MODE_ROTATION_IDENTITY { return Err(Miss::Never); }
                return Self::on(&adapter, &output, wanted);
            }
        }
        Err(Miss::Later)
    }

    fn on(adapter: &Com, output: &Com, wanted: Rect) -> Result<Self, Miss> {
        let (mut device, mut context) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: with an adapter the driver type has to be unknown. Both results are owned below.
        let hr = unsafe { D3D11CreateDevice(adapter.0, D3D_DRIVER_TYPE_UNKNOWN, ptr::null_mut(), 0, ptr::null(), 0, D3D11_SDK_VERSION, &mut device, ptr::null_mut(), &mut context) };
        let (device, context) = (Com::new(hr, device)?, Com::new(hr, context)?);
        let (width, height) = (wanted.width() as u32, wanted.height() as u32);
        let desc = TextureDesc { width, height, mip_levels: 1, array_size: 1, format: DXGI_FORMAT_B8G8R8A8_UNORM, samples: 1, usage: D3D11_USAGE_STAGING, cpu_access: D3D11_CPU_ACCESS_READ, ..Default::default() };
        let mut raw = ptr::null_mut();
        // SAFETY: ID3D11Device::CreateTexture2D, without initial data.
        let hr = unsafe { device.method::<unsafe extern "system" fn(*mut c_void, *const TextureDesc, *const c_void, *mut *mut c_void) -> i32>(DEVICE_CREATE_TEXTURE2D)(device.0, &desc, ptr::null(), &mut raw) };
        let staging = Com::new(hr, raw)?;
        let output = output.query(&IID_OUTPUT1)?;
        Ok(Self { frames: Some(duplicate(&output, &device)?), staging, context, output, device, width, height, first: true })
    }

    /// Windows ends a duplication when the desktop or the mode of the screen changes. The rest is still good.
    fn renew(&mut self) -> Result<(), Miss> {
        // The old one goes first, although it is of no use: Windows gives one to each process and monitor.
        self.frames = None;
        self.frames = Some(duplicate(&self.output, &self.device)?);
        self.first = true;
        Ok(())
    }

    /// Copies what changed since the last time, without waiting. False when nothing did.
    fn update(&mut self, shot: &mut Shot) -> Result<bool, i32> {
        let Some(frames) = &self.frames else { return Err(E_POINTER) };
        let (mut info, mut raw) = (FrameInfo::default(), ptr::null_mut());
        let wait = if self.first { FIRST_PICTURE_MS } else { 0 };
        // SAFETY: IDXGIOutputDuplication::AcquireNextFrame.
        let hr = unsafe { frames.method::<unsafe extern "system" fn(*mut c_void, u32, *mut FrameInfo, *mut *mut c_void) -> i32>(DUPLICATION_ACQUIRE_NEXT_FRAME)(frames.0, wait, &mut info, &mut raw) };
        if hr == DXGI_ERROR_WAIT_TIMEOUT { return Ok(false); }
        if hr < 0 { return Err(hr); }
        // It is given back at once: while it is on loan Windows cannot prepare the next one.
        let _loan = Loan(frames);
        let texture = Com::new(hr, raw)?.query(&IID_TEXTURE2D)?;
        if info.last_present == 0 { return Ok(false); }
        let mut desc = TextureDesc::default();
        // SAFETY: ID3D11Texture2D::GetDesc.
        unsafe { texture.method::<unsafe extern "system" fn(*mut c_void, *mut TextureDesc)>(TEXTURE2D_GET_DESC)(texture.0, &mut desc) };
        if (desc.width, desc.height, desc.format) != (self.width, self.height, DXGI_FORMAT_B8G8R8A8_UNORM) { return Err(DXGI_ERROR_UNSUPPORTED); }
        let whole = RECT { left: 0, top: 0, right: self.width as i32, bottom: self.height as i32 };
        let parts = if self.first { None } else { self.parts(frames, info.metadata_size) };
        // SAFETY: ID3D11DeviceContext::CopyResource and CopySubresourceRegion between textures of the same size and format; the
        // parts were cut to that size.
        unsafe {
            match &parts {
                None => self.context.method::<unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void)>(CONTEXT_COPY_RESOURCE)(self.context.0, self.staging.0, texture.0),
                Some(parts) => for part in parts {
                    let region = Region3d { left: part.left as u32, top: part.top as u32, front: 0, right: part.right as u32, bottom: part.bottom as u32, back: 1 };
                    self.context.method::<unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, u32, *mut c_void, u32, *const Region3d)>(CONTEXT_COPY_SUBRESOURCE_REGION)(
                        self.context.0, self.staging.0, 0, region.left, region.top, 0, texture.0, 0, &region);
                },
            }
        }
        let mut mapped = Mapped { data: ptr::null_mut(), row_pitch: 0, depth_pitch: 0 };
        // SAFETY: ID3D11DeviceContext::Map for reading, which waits for the copy, and Unmap once the rows are out. The rows are
        // read inside the size the texture was made with.
        unsafe {
            let hr = self.context.method::<unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, *mut Mapped) -> i32>(CONTEXT_MAP)(self.context.0, self.staging.0, 0, D3D11_MAP_READ, 0, &mut mapped);
            if hr < 0 { return Err(hr); }
            if mapped.data.is_null() { return Err(E_POINTER); }
            for part in parts.as_deref().unwrap_or(&[whole]) { shot.copy(mapped.data, mapped.row_pitch as usize, *part); }
            self.context.method::<unsafe extern "system" fn(*mut c_void, *mut c_void, u32)>(CONTEXT_UNMAP)(self.context.0, self.staging.0, 0);
        }
        self.first = false;
        Ok(true)
    }

    /// The parts of the picture that are new, or `None` when it is better or safer to copy all of it.
    fn parts(&self, frames: &Com, metadata_size: u32) -> Option<Vec<RECT>> {
        let moved: Vec<MoveRect> = list(frames, DUPLICATION_GET_FRAME_MOVE_RECTS, metadata_size)?;
        let dirty: Vec<RECT> = list(frames, DUPLICATION_GET_FRAME_DIRTY_RECTS, metadata_size)?;
        // The picture is already the final one, so what moved is copied from where it ended.
        let parts: Vec<RECT> = moved.iter().map(|m| m.to).chain(dirty).map(|r| RECT {
            left: r.left.max(0), top: r.top.max(0), right: r.right.min(self.width as i32), bottom: r.bottom.min(self.height as i32),
        }).filter(|r| r.left < r.right && r.top < r.bottom).collect();
        let area: i64 = parts.iter().map(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top)).sum();
        (!parts.is_empty() && area * 2 < i64::from(self.width) * i64::from(self.height)).then_some(parts)
    }
}

/// What a frame says of itself: where it moved or where it is new.
fn list<T: Clone + Default>(frames: &Com, index: usize, metadata_size: u32) -> Option<Vec<T>> {
    if metadata_size == 0 { return None; }
    let mut list = vec![T::default(); metadata_size as usize / size_of::<T>() + 1];
    let mut used = 0;
    // SAFETY: only called for GetFrameMoveRects and GetFrameDirtyRects, with the structure each of them fills. The size is in bytes.
    let hr = unsafe { frames.method::<unsafe extern "system" fn(*mut c_void, u32, *mut T, *mut u32) -> i32>(index)(frames.0, (list.len() * size_of::<T>()) as u32, list.as_mut_ptr(), &mut used) };
    list.truncate(used as usize / size_of::<T>());
    (hr >= 0).then_some(list)
}

/// The screen as GDI sees it, borrowed for one copy: it is void after a change of mode.
struct ScreenDc(HDC);
impl Drop for ScreenDc {
    // SAFETY: a DC that GetDC gave for the whole screen.
    fn drop(&mut self) { unsafe { ReleaseDC(ptr::null_mut(), self.0) }; }
}

/// The bitmap GDI copies the screen to. One is kept for every monitor, and made again when the size is another.
struct Canvas { dc: HDC, bitmap: HBITMAP, old: HGDIOBJ, bits: *mut u8, width: i32, height: i32 }

impl Canvas {
    fn new(screen: &ScreenDc, width: i32, height: i32) -> Option<Self> {
        let info = BITMAPINFO {
            // A negative height puts the top row first.
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() },
            ..Default::default()
        };
        // SAFETY: what was created is owned from the first line on, so that a failure half way releases it.
        unsafe {
            let mut canvas = Self { dc: CreateCompatibleDC(screen.0), bitmap: ptr::null_mut(), old: ptr::null_mut(), bits: ptr::null_mut(), width, height };
            if canvas.dc.is_null() { return None; }
            let mut bits = ptr::null_mut();
            canvas.bitmap = CreateDIBSection(screen.0, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if canvas.bitmap.is_null() || bits.is_null() { return None; }
            canvas.bits = bits.cast();
            canvas.old = SelectObject(canvas.dc, canvas.bitmap);
            (!canvas.old.is_null()).then_some(canvas)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: both are ours. A bitmap can only be deleted once it is out of its DC.
        unsafe {
            if !self.old.is_null() { SelectObject(self.dc, self.old); }
            if !self.bitmap.is_null() { DeleteObject(self.bitmap); }
            if !self.dc.is_null() { DeleteDC(self.dc); }
        }
    }
}

fn gdi(canvas: &mut Option<Canvas>, shot: &mut Shot) -> Result<(), String> {
    let failed = || "Windows no deja ver la pantalla ahora: puede estar bloqueada o mostrar un aviso de seguridad.".to_owned();
    let (width, height) = (shot.rect.width(), shot.rect.height());
    // SAFETY: null is the whole screen.
    let screen = ScreenDc(unsafe { GetDC(ptr::null_mut()) });
    if screen.0.is_null() { return Err(failed()); }
    if canvas.as_ref().is_none_or(|c| (c.width, c.height) != (width, height)) {
        // The old one goes first: two of a large monitor are 66 MB.
        *canvas = None;
        *canvas = Canvas::new(&screen, width, height);
    }
    let canvas = canvas.as_ref().ok_or_else(failed)?;
    // Without CAPTUREBLT, which makes the user's pointer blink at every copy. The windows it was for are part of the screen since
    // Windows 8 draws all of them together.
    // SAFETY: the bitmap has the size of the copy, and GdiFlush ends it before the bits are read.
    unsafe {
        if BitBlt(canvas.dc, 0, 0, width, height, screen.0, shot.rect.left, shot.rect.top, SRCCOPY) == 0 { return Err(failed()); }
        GdiFlush();
        shot.copy(canvas.bits, width as usize * 4, RECT { left: 0, top: 0, right: width, bottom: height });
    }
    Ok(())
}

enum Source {
    Duplicate(Box<Duplicate>),
    /// GDI, until it is time to try the duplication again, if it ever is. The second value is how long it was waited for.
    Gdi(Option<(Instant, Duration)>),
}

impl Source {
    /// `waited` is how long the last failure was waited out.
    fn open(rect: Rect, waited: Duration) -> Self {
        Duplicate::open(rect).map_or_else(|miss| Self::without(miss, (waited * 2).clamp(RETRY, LONGEST_RETRY)), |duplicate| Self::Duplicate(Box::new(duplicate)))
    }
    fn without(miss: Miss, wait: Duration) -> Self {
        Self::Gdi(match miss { Miss::Never => None, Miss::Later => Some((Instant::now() + wait, wait)) })
    }
}

/// One monitor and how it is seen.
struct Eye {
    source: Source,
    shot: Shot,
    /// The shot holds a picture.
    seen: bool,
    /// Of the shot, until it changes.
    thumb: Option<Thumb>,
}

impl Eye {
    fn new(rect: Rect, source: Source) -> Self {
        let (width, height) = (rect.width() as usize, rect.height() as usize);
        Self { source, shot: Shot { rect, width, height, stride: width * 4, bgrx: vec![0; width * 4 * height] }, seen: false, thumb: None }
    }

    fn refresh(&mut self, canvas: &mut Option<Canvas>) -> Result<(), String> {
        if let Source::Gdi(Some((until, waited))) = self.source { if Instant::now() >= until { self.source = Source::open(self.shot.rect, waited); } }
        if let Source::Duplicate(duplicate) = &mut self.source {
            match duplicate.update(&mut self.shot) {
                Ok(true) => { (self.seen, self.thumb) = (true, None); return Ok(()); }
                Ok(false) if self.seen => return Ok(()),
                Ok(false) => {}
                Err(hr) => {
                    let renewed = match Miss::from(hr) { Miss::Later => duplicate.renew(), never => Err(never) };
                    if let Err(miss) = renewed { self.source = Source::without(miss, RETRY); }
                }
            }
        }
        // Also for the first picture of a duplication that has none yet: whatever is drawn after this one, it will tell.
        gdi(canvas, &mut self.shot)?;
        (self.seen, self.thumb) = (true, None);
        Ok(())
    }
}

/// Owns the capture devices of one thread. Desktop Duplication first; GDI when it is not available.
#[derive(Default)]
pub struct Eyes { eyes: Vec<(u8, Eye)>, canvas: Option<Canvas> }

impl Eyes {
    pub fn new() -> Self { Self::default() }

    fn look(&mut self, monitor: &Monitor) -> Result<&mut Eye, String> {
        if monitor.rect.width() <= 0 || monitor.rect.height() <= 0 { return Err("El monitor no tiene tamaño.".into()); }
        let place = self.eyes.iter().position(|(index, eye)| *index == monitor.index && eye.shot.rect == monitor.rect).unwrap_or_else(|| {
            // The same monitor with another size or place is another one: what was open for it is of no use.
            self.eyes.retain(|(index, _)| *index != monitor.index);
            self.eyes.push((monitor.index, Eye::new(monitor.rect, Source::open(monitor.rect, Duration::ZERO))));
            self.eyes.len() - 1
        });
        let eye = &mut self.eyes[place].1;
        eye.refresh(&mut self.canvas)?;
        Ok(eye)
    }

    /// The screen now. A screen that has not changed gives the last picture again.
    pub fn grab(&mut self, monitor: &Monitor) -> Result<&Shot, String> { self.look(monitor).map(|eye| &eye.shot) }

    pub fn thumb(&mut self, monitor: &Monitor) -> Result<Thumb, String> {
        let eye = self.look(monitor)?;
        Ok(eye.thumb.get_or_insert_with(|| diff::thumb(&eye.shot.bgrx, eye.shot.width, eye.shot.height, eye.shot.stride)).clone())
    }
}

/// For each of the `to` pixels of a side, the first of the `from` pixels it covers and how much each one counts, out of 256.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<u16>)> {
    (0..to).map(|n| {
        // Measured in parts of a source pixel, so that both edges are whole numbers.
        let (low, high) = (n * from, (n + 1) * from);
        let mut given = 0;
        let weights = (low / to..high.div_ceil(to)).map(|pixel| {
            let covered = ((pixel + 1) * to).min(high) - low;
            // Rounded on the running total: they always add up to 256, and a white page stays white.
            let total = (covered * 256 + from / 2) / from;
            let weight = (total - given) as u16;
            given = total;
            weight
        }).collect();
        (low / to, weights)
    }).collect()
}

/// `region` scaled to `width` x `height`, 24-bit BGR. Every source pixel counts for the area it has in the result: taking the
/// nearest one instead breaks the strokes of small text.
fn scaled(shot: &Shot, region: Rect, width: usize, height: usize) -> Vec<u8> {
    let (left, top) = ((region.left - shot.rect.left) as usize * 4, (region.top - shot.rect.top) as usize);
    let (columns, rows) = (shares(region.width() as usize, width), shares(region.height() as usize, height));
    let mut out = Vec::with_capacity(width * height * 3);
    // Rows first: they are added up whole, which the compiler does many pixels at a time.
    let mut sums = vec![0u16; region.width() as usize * 4];
    for (first, weights) in &rows {
        sums.fill(0);
        for (row, weight) in (top + first..).zip(weights) {
            let start = row * shot.stride + left;
            for (sum, value) in sums.iter_mut().zip(&shot.bgrx[start..start + region.width() as usize * 4]) { *sum += u16::from(*value) * weight; }
        }
        for (first, weights) in &columns {
            let (mut b, mut g, mut r) = (1 << 15, 1 << 15, 1 << 15);
            for (pixel, weight) in sums[first * 4..].as_chunks::<4>().0.iter().zip(weights) {
                let weight = u32::from(*weight);
                b += u32::from(pixel[0]) * weight;
                g += u32::from(pixel[1]) * weight;
                r += u32::from(pixel[2]) * weight;
            }
            out.extend_from_slice(&[(b >> 16) as u8, (g >> 16) as u8, (r >> 16) as u8]);
        }
    }
    out
}

/// `region` of the shot (physical pixels, inside it), scaled to `width` x `height` by averaging, as JPEG.
pub fn jpeg(shot: &Shot, region: Rect, width: u32, height: u32, quality: u8) -> Result<Vec<u8>, String> {
    let inside = region.left >= shot.rect.left && region.top >= shot.rect.top && region.right <= shot.rect.right && region.bottom <= shot.rect.bottom;
    if !inside || region.width() <= 0 || region.height() <= 0 { return Err("La región pedida no está dentro de la imagen de la pantalla.".into()); }
    let (Ok(w @ 1..), Ok(h @ 1..)) = (u16::try_from(width), u16::try_from(height)) else { return Err("El tamaño pedido para la imagen no es válido.".into()) };
    let bgr = scaled(shot, region, usize::from(w), usize::from(h));
    let mut out = Vec::with_capacity(bgr.len() / 8);
    Encoder::new(&mut out, quality.clamp(1, 100)).encode(&bgr, w, h, ColorType::Bgr).map_err(|e| format!("No se pudo codificar la imagen de la pantalla: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

    /// The worker does this for its whole process before anything else.
    fn physical_pixels() { unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }; }

    /// A picture whose top left corner is not that of the desktop. `grey` gives each pixel.
    fn shot(width: usize, height: usize, grey: impl Fn(usize, usize) -> u8) -> Shot {
        let bgrx = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| { let v = grey(x, y); [v, v, v, 255] }).collect();
        Shot { rect: Rect { left: -100, top: 50, right: width as i32 - 100, bottom: height as i32 + 50 }, width, height, stride: width * 4, bgrx }
    }
    fn monitor(index: u8, left: i32, width: i32, scale_percent: u16) -> Monitor {
        Monitor { index, rect: Rect { left, top: 0, right: left + width, bottom: 1080 }, primary: left == 0, scale_percent }
    }

    #[test]
    fn the_structures_have_the_size_the_system_expects() {
        assert_eq!((size_of::<OutputDesc>(), size_of::<FrameInfo>(), size_of::<MoveRect>(), size_of::<TextureDesc>(), size_of::<Region3d>(), size_of::<Mapped>()), (96, 48, 24, 44, 24, 16));
    }

    #[test]
    fn any_change_of_the_monitors_changes_the_layout() {
        let two = [monitor(0, 0, 1920, 100), monitor(1, 1920, 1920, 100)];
        assert_eq!(layout(&two), layout(&[two[0], two[1]]));
        let others: [&[Monitor]; 6] = [&[], &two[..1], &[two[1], two[0]], &[two[0], monitor(1, -1920, 1920, 100)], &[two[0], monitor(1, 1920, 2560, 100)], &[two[0], monitor(1, 1920, 1920, 150)]];
        for (i, other) in others.iter().enumerate() {
            assert_ne!(layout(&two), layout(other), "{i}");
            assert!(others[..i].iter().all(|earlier| layout(earlier) != layout(other)), "{i}");
        }
        assert!(layout(&two) < 1 << 53);
    }

    #[test]
    fn every_pixel_counts_for_the_area_it_has_in_the_result() {
        for (from, to) in [(1920, 1280), (3840, 1280), (1366, 1280), (1080, 720), (7, 7), (5, 3), (3, 5), (1, 9), (1000, 1)] {
            let shares = shares(from, to);
            assert_eq!(shares.len(), to);
            for (first, weights) in &shares {
                assert_eq!(weights.iter().sum::<u16>(), 256, "{from} to {to}");
                assert!(first + weights.len() <= from, "{from} to {to}");
            }
            assert_eq!(shares[0].0, 0);
            assert_eq!(shares.last().map(|(first, weights)| first + weights.len()), Some(from));
        }
        assert_eq!(shares(3, 2), [(0, vec![171, 85]), (1, vec![85, 171])]);
    }

    #[test]
    fn a_smaller_picture_is_the_average_and_not_a_choice_of_pixels() {
        let stripes = shot(400, 200, |x, _| if x % 2 == 0 { 0 } else { 200 });
        assert!(scaled(&stripes, stripes.rect, 200, 100).iter().all(|v| *v == 100), "strokes one pixel wide turn grey, none disappears");
        let white = shot(400, 200, |_, _| 255);
        assert!(scaled(&white, white.rect, 133, 71).iter().all(|v| *v == 255));
        // Two thirds of the size: each pixel is one and a half of the original.
        let thirds = shot(3, 3, |x, _| [0, 90, 240][x]);
        assert_eq!(scaled(&thirds, thirds.rect, 2, 1).as_chunks::<3>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), [30, 190]);
    }

    #[test]
    fn a_region_is_cut_at_its_place_on_the_desktop() {
        let ramp = shot(20, 10, |x, y| (x * 10 + y) as u8);
        let region = Rect { left: -95, top: 52, right: -92, bottom: 54 };
        let cut: Vec<u8> = scaled(&ramp, region, 3, 2).as_chunks::<3>().0.iter().map(|p| p[0]).collect();
        assert_eq!(cut, [52, 62, 72, 53, 63, 73]);
        let mut colours = shot(1, 1, |_, _| 0);
        colours.bgrx = vec![10, 20, 30, 40];
        assert_eq!(scaled(&colours, colours.rect, 1, 1), [10, 20, 30], "blue, green and red, in the order the encoder is told");
    }

    /// The size a JPEG says it has, from its frame header.
    fn size(jpeg: &[u8]) -> (u16, u16) {
        let at = jpeg.windows(2).position(|w| w == [0xff, 0xc0]).expect("a baseline frame");
        (u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]))
    }

    #[test]
    fn a_jpeg_has_the_size_that_was_asked_for() {
        let picture = shot(320, 180, |x, y| (x ^ y) as u8);
        let image = jpeg(&picture, picture.rect, 160, 90, 70).unwrap();
        assert!(image.starts_with(&[0xff, 0xd8]) && image.ends_with(&[0xff, 0xd9]));
        assert_eq!(size(&image), (160, 90));
        assert_eq!(size(&jpeg(&picture, Rect { left: -100, top: 50, right: -84, bottom: 66 }, 16, 16, 0).unwrap()), (16, 16));
        assert!(jpeg(&picture, picture.rect, 160, 90, 95).unwrap().len() > image.len());
    }

    #[test]
    fn a_region_outside_the_picture_or_an_impossible_size_is_refused() {
        let picture = shot(32, 32, |_, _| 0);
        let r = picture.rect;
        for region in [Rect { left: r.left - 1, ..r }, Rect { bottom: r.bottom + 1, ..r }, Rect { right: r.left, ..r }, Rect { top: r.bottom, bottom: r.top, ..r }] { assert!(jpeg(&picture, region, 16, 16, 70).is_err(), "{region:?}"); }
        for (w, h) in [(0, 16), (16, 0), (70_000, 16)] { assert!(jpeg(&picture, r, w, h, 70).is_err(), "{w}x{h}"); }
    }

    // What follows reads the real screen when there is one, and never looks at what is on it.

    /// Windows gives one duplication of a monitor to each process, so these take turns.
    static SCREEN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn my_turn() -> std::sync::MutexGuard<'static, ()> { SCREEN.lock().unwrap_or_else(|e| e.into_inner()) }

    #[test]
    fn the_monitors_are_numbered_from_the_primary() {
        physical_pixels();
        let monitors = monitors();
        for (i, m) in monitors.iter().enumerate() {
            assert_eq!((usize::from(m.index), m.primary), (i, i == 0));
            assert!(m.rect.width() > 0 && m.rect.height() > 0 && m.scale_percent >= 100);
        }
        if let Some(first) = monitors.first() { assert_eq!((first.rect.left, first.rect.top), (0, 0)); }
    }

    #[test]
    fn a_picture_of_a_monitor_has_its_size_every_time() {
        physical_pixels();
        let _turn = my_turn();
        let (monitors, mut eyes) = (monitors(), Eyes::new());
        for monitor in monitors.iter().chain(&monitors) {
            // Nothing to see with the session locked or without one.
            let Ok(shot) = eyes.grab(monitor) else { continue };
            assert_eq!(shot.rect, monitor.rect);
            assert_eq!((shot.width as i32, shot.height as i32, shot.stride), (monitor.rect.width(), monitor.rect.height(), shot.width * 4));
            assert_eq!(shot.bgrx.len(), shot.stride * shot.height);
            assert_eq!(eyes.eyes.iter().filter(|(index, _)| *index == monitor.index).count(), 1);
        }
        // A part of the first monitor, as if it had just become smaller: the old picture must not be given for it.
        if let Some(monitor) = monitors.first() {
            let smaller = Monitor { rect: Rect { right: monitor.rect.right / 2, ..monitor.rect }, ..*monitor };
            if let Ok(shot) = eyes.grab(&smaller) { assert_eq!((shot.width as i32, shot.bgrx.len()), (smaller.rect.width(), shot.stride * shot.height)); }
        }
        assert!(eyes.grab(&Monitor { rect: Rect { left: 0, top: 0, right: 0, bottom: 0 }, index: 0, primary: true, scale_percent: 100 }).is_err());
    }

    #[test]
    fn a_duplication_that_windows_ended_is_opened_again() {
        physical_pixels();
        let _turn = my_turn();
        let Some(monitor) = monitors().into_iter().next() else { return };
        // Another part of this process may take the monitor in between, but not every time.
        let renewed: Vec<bool> = (0..3).filter_map(|_| Duplicate::open(monitor.rect).ok()).map(|mut duplicate| duplicate.renew().is_ok()).collect();
        assert!(renewed.is_empty() || renewed.contains(&true));
    }

    #[test]
    fn a_monitor_without_duplication_is_seen_through_gdi_and_tried_again_later() {
        let nowhere = Rect { left: 900_000, top: 0, right: 900_016, bottom: 16 };
        let waits: Vec<_> = [Duration::ZERO, RETRY, RETRY * 2, LONGEST_RETRY].map(|waited| match Source::open(nowhere, waited) { Source::Gdi(Some((_, wait))) => wait, _ => Duration::ZERO }).to_vec();
        assert_eq!(waits, [RETRY, RETRY * 2, RETRY * 4, LONGEST_RETRY]);
        assert!(matches!(Source::without(Miss::from(DXGI_ERROR_UNSUPPORTED), RETRY), Source::Gdi(None)), "what this card cannot do is not tried again");
    }

    #[test]
    #[ignore = "a benchmark: reads the screen for some seconds and prints times and sizes only"]
    fn how_long_the_eyes_take() {
        physical_pixels();
        let _turn = my_turn();
        fn took(run: impl FnOnce()) -> f64 { let start = Instant::now(); run(); start.elapsed().as_secs_f64() * 1000.0 }
        fn say(name: &str, mut ms: Vec<f64>) {
            ms.sort_by(f64::total_cmp);
            match ms[..] {
                [] => println!("  {name}: never happened"),
                [low, ..] => println!("  {name}: {:.2} ms (from {low:.2} to {:.2}, {} times)", ms[ms.len() / 2], ms[ms.len() - 1], ms.len()),
            }
        }
        let times = |n: usize, run: &mut dyn FnMut()| (0..n).map(|_| took(&mut *run)).collect::<Vec<_>>();
        for m in monitors() {
            println!("monitor {} of {}x{} at {} %", m.index, m.rect.width(), m.rect.height(), m.scale_percent);
            let mut canvas = None;
            let mut by_gdi = Eye::new(m.rect, Source::Gdi(None));
            say("grab by GDI", times(40, &mut || by_gdi.refresh(&mut canvas).unwrap()));
            let mut opened = Err(Miss::Never);
            say("open a duplication", times(1, &mut || opened = Duplicate::open(m.rect)));
            if let Ok(mut duplicate) = opened {
                let mut eye = Eye::new(m.rect, Source::Gdi(None));
                let (mut whole, mut some, mut none) = (vec![], vec![], vec![]);
                for round in 0..200 {
                    // Every tenth time from the beginning, which copies everything.
                    if round % 10 == 0 && duplicate.renew().is_err() { break; }
                    let first = duplicate.first;
                    let mut new = false;
                    let ms = took(|| new = duplicate.update(&mut eye.shot).unwrap());
                    if !new { &mut none } else if first { &mut whole } else { &mut some }.push(ms);
                    std::thread::sleep(Duration::from_millis(16));
                }
                say("grab by duplication, everything", whole);
                say("grab by duplication, only what changed", some);
                say("grab by duplication, nothing changed", none);
                // Both must see the same, also after many partial copies. Only a moment without changes can tell.
                let still = (0..300).find(|_| {
                    duplicate.update(&mut eye.shot).unwrap();
                    by_gdi.refresh(&mut canvas).unwrap();
                    !duplicate.update(&mut eye.shot).unwrap()
                });
                let different = by_gdi.shot.bgrx.as_chunks::<4>().0.iter().zip(eye.shot.bgrx.as_chunks::<4>().0).filter(|(a, b)| a[..3] != b[..3]).count();
                println!("  pixels that GDI and duplication see differently: {different} of {} (after {still:?} tries)", m.rect.width() * m.rect.height());
            } else { println!("  no duplication here"); }
            let shot = &by_gdi.shot;
            say("thumb", times(40, &mut || { diff::thumb(&shot.bgrx, shot.width, shot.height, shot.stride); }));
            let (width, height) = crate::geometry::fit(m.rect.width() as u32, m.rect.height() as u32, 1280, 1280);
            say(&format!("scale to {width}x{height}"), times(20, &mut || { scaled(shot, shot.rect, width as usize, height as usize); }));
            for quality in [60, 75, 90] {
                let bytes = jpeg(shot, shot.rect, width, height, quality).unwrap().len();
                say(&format!("jpeg at quality {quality}, scaling included, {bytes} bytes"), times(20, &mut || { jpeg(shot, shot.rect, width, height, quality).unwrap(); }));
            }
        }
    }
}
