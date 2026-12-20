//! Window-scoped UI Automation backend.
//!
//! This module intentionally uses the stable COM ABI directly instead of a generated UIA
//! wrapper. The vtable slots and signatures below match the Windows SDK
//! `UIAutomationClient.h` interfaces. It is compiled only on Windows.

#![cfg(target_os = "windows")]

use std::{collections::VecDeque, ffi::c_void, mem, ptr, slice};

use ring::digest::{digest, SHA256};

use super::{Action, Snapshot, Target};

const MAX_NODES: usize = 160;
const MAX_DEPTH: usize = 8;
const MAX_AX_BYTES: usize = 10 * 1024;
const AX_TRUNCATED: &str = "[AX output truncated at byte limit]\n";
const MAX_HINT_CONTROLS: usize = 32;
const MAX_NAME_CHARS: usize = 512;
const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 2;

// Identifiers and method/property IDs are from UIAutomationClient.h / UIAutomationCore.h.
const UIA_CLSID: Guid = Guid::new(
    0xff48dba4,
    0x60ef,
    0x4201,
    [0xaa, 0x87, 0x54, 0x10, 0x3e, 0xef, 0x59, 0x4e],
);
const UIA_IID: Guid = Guid::new(
    0x30cbe57d,
    0xd9d0,
    0x452a,
    [0xab, 0x13, 0x7a, 0xc5, 0xac, 0x48, 0x25, 0xee],
);
const IID_INVOKE: Guid = Guid::new(
    0xfb377fbe,
    0x8ea6,
    0x46d5,
    [0x9c, 0x73, 0x64, 0x99, 0x64, 0x2d, 0x30, 0x59],
);
const IID_VALUE: Guid = Guid::new(
    0xa94cd8b1,
    0x0844,
    0x4cd6,
    [0x9d, 0x2d, 0x64, 0x05, 0x37, 0xab, 0x39, 0xe9],
);
const IID_TOGGLE: Guid = Guid::new(
    0x94cf8058,
    0x9b8d,
    0x4ab9,
    [0x8b, 0xfd, 0x4c, 0xd0, 0xa3, 0x3c, 0x8c, 0x70],
);
const IID_SELECTION_ITEM: Guid = Guid::new(
    0xa8efa66a,
    0x0fda,
    0x421a,
    [0x91, 0x94, 0x38, 0x02, 0x1f, 0x35, 0x78, 0xea],
);
const IID_SCROLL: Guid = Guid::new(
    0x88f4d42a,
    0xe881,
    0x459d,
    [0xa7, 0x7c, 0x73, 0xbb, 0xbb, 0x7e, 0x02, 0xdc],
);

const UIA_PATTERN_INVOKE: i32 = 10000;
const UIA_PATTERN_SELECTION_ITEM: i32 = 10010;
const UIA_PATTERN_SCROLL: i32 = 10004;
const UIA_PATTERN_TOGGLE: i32 = 10015;
const UIA_PATTERN_VALUE: i32 = 10002;
// IUIAutomationElement typed getter slots, including IUnknown (SDK 26100).
const UIA_PROPERTY_NAME: usize = 23;
const UIA_PROPERTY_AUTOMATION_ID: usize = 29;
const UIA_PROPERTY_CLASS_NAME: usize = 30;
const UIA_BUTTON: i32 = 50000;
const UIA_EDIT: i32 = 50004;
const UIA_SCROLL_LARGE_DECREMENT: i32 = 0;
const UIA_SCROLL_LARGE_INCREMENT: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}
impl Guid {
    const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

#[repr(C)]
struct SafeArray {
    dimensions: u16,
    features: u16,
    element_size: u32,
    locks: u32,
    data: *mut c_void,
    bounds: [SafeArrayBound; 1],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct SafeArrayBound {
    elements: u32,
    lower_bound: i32,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        result: *mut *mut c_void,
    ) -> i32;
}
#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysStringLen(value: *const u16) -> u32;
    fn SysFreeString(value: *mut u16);
    fn SafeArrayGetDim(array: *mut SafeArray) -> u32;
    fn SafeArrayGetElemsize(array: *mut SafeArray) -> u32;
    fn SafeArrayGetLBound(array: *mut SafeArray, dimension: u32, bound: *mut i32) -> i32;
    fn SafeArrayGetUBound(array: *mut SafeArray, dimension: u32, bound: *mut i32) -> i32;
    fn SafeArrayGetElement(array: *mut SafeArray, indices: *const i32, value: *mut c_void) -> i32;
    fn SafeArrayDestroy(array: *mut SafeArray) -> i32;
    fn SysAllocStringLen(value: *const u16, length: u32) -> *mut u16;
}

struct ComApartment;
impl ComApartment {
    fn enter() -> Result<Self, String> {
        // S_FALSE also succeeds and still requires CoUninitialize; RPC_E_CHANGED_MODE does not.
        let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED) };
        if hr < 0 {
            return Err(format!(
                "UI Automation COM initialization failed (HRESULT {hr:#x})."
            ));
        }
        Ok(Self)
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// An owned COM reference. Interface calls stay on the initializing STA thread.
struct ComPtr(*mut c_void);
impl ComPtr {
    unsafe fn from_out(value: *mut c_void) -> Result<Self, String> {
        if value.is_null() {
            Err("UI Automation returned an empty interface.".into())
        } else {
            Ok(Self(value))
        }
    }
    fn vtable(&self) -> *const *const c_void {
        unsafe { *(self.0 as *const *const *const c_void) }
    }
    unsafe fn slot<F: Copy>(&self, index: usize) -> F {
        mem::transmute_copy(&*self.vtable().add(index))
    }
    fn release(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let f: extern "system" fn(*mut c_void) -> u32 = self.slot(2);
                f(self.0);
            }
            self.0 = ptr::null_mut();
        }
    }
}
impl Drop for ComPtr {
    fn drop(&mut self) {
        self.release();
    }
}

struct Bstr(*mut u16);
impl Bstr {
    fn read(value: *mut u16) -> String {
        if value.is_null() {
            return String::new();
        }
        let len = unsafe { SysStringLen(value) } as usize;
        let text = if len > MAX_NAME_CHARS {
            String::new()
        } else {
            String::from_utf16_lossy(unsafe { slice::from_raw_parts(value, len) })
        };
        unsafe { SysFreeString(value) };
        text
    }
    fn new(value: &str) -> Result<Self, String> {
        if value.len() > 4096 || value.contains('\0') {
            return Err("UIA value is outside the permitted bounds.".into());
        }
        let wide: Vec<u16> = value.encode_utf16().collect();
        let p = unsafe { SysAllocStringLen(wide.as_ptr(), wide.len() as u32) };
        if p.is_null() {
            Err("Unable to allocate UIA value.".into())
        } else {
            Ok(Self(p))
        }
    }
}
impl Drop for Bstr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SysFreeString(self.0) }
        }
    }
}

struct SafeArrayRef(*mut SafeArray);
impl Drop for SafeArrayRef {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                SafeArrayDestroy(self.0);
            }
        }
    }
}

fn checked(hr: i32, what: &str) -> Result<(), String> {
    if hr < 0 {
        Err(format!("UI Automation {what} failed (HRESULT {hr:#x})."))
    } else {
        Ok(())
    }
}

fn automation() -> Result<(ComApartment, ComPtr), String> {
    let apartment = ComApartment::enter()?;
    let mut raw = ptr::null_mut();
    checked(
        unsafe {
            CoCreateInstance(
                &UIA_CLSID,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &UIA_IID,
                &mut raw,
            )
        },
        "client creation",
    )?;
    Ok((apartment, unsafe { ComPtr::from_out(raw)? }))
}

fn element_from_handle(automation: &ComPtr, hwnd: isize) -> Result<ComPtr, String> {
    let mut raw = ptr::null_mut();
    // IUIAutomation::ElementFromHandle is vtable slot 6 (IUnknown 0..2; method index 3).
    let f: extern "system" fn(*mut c_void, isize, *mut *mut c_void) -> i32 =
        unsafe { automation.slot(6) };
    checked(f(automation.0, hwnd, &mut raw), "ElementFromHandle")?;
    unsafe { ComPtr::from_out(raw) }
}

// Avoid VARIANT layout and ownership entirely. These SDK slots return
// 32-bit signed integers (including BOOL) through an out pointer.
fn integer(element: &ComPtr, slot: usize) -> Result<i32, String> {
    let mut n = 0;
    let get: extern "system" fn(*mut c_void, *mut i32) -> i32 = unsafe { element.slot(slot) };
    checked(get(element.0, &mut n), "integer property")?;
    Ok(n)
}
fn process_id(element: &ComPtr) -> Result<u32, String> {
    let pid = integer(element, 20)?;
    if pid <= 0 {
        return Err("Missing UIA process identity.".into());
    }
    Ok(pid as u32)
}
fn native_hwnd(element: &ComPtr) -> Result<isize, String> {
    let mut value = 0isize;
    // UIA_HWND is an HWND-sized pointer, unlike the other integral VARIANT properties.
    // IUIAutomationElement::get_CurrentNativeWindowHandle is absolute vtable slot 36.
    let get: extern "system" fn(*mut c_void, *mut isize) -> i32 = unsafe { element.slot(36) };
    checked(get(element.0, &mut value), "native window identity read")?;
    Ok(value)
}
fn is_password(element: &ComPtr) -> Result<bool, String> {
    Ok(integer(element, 35)? != 0)
}
fn property_text(element: &ComPtr, slot: usize) -> Result<String, String> {
    let mut raw = ptr::null_mut();
    let get: extern "system" fn(*mut c_void, *mut *mut u16) -> i32 = unsafe { element.slot(slot) };
    checked(get(element.0, &mut raw), "string property")?;
    Ok(Bstr::read(raw))
}
fn control_type(element: &ComPtr) -> Result<i32, String> {
    integer(element, 21)
}

fn runtime_id(element: &ComPtr) -> Result<Vec<i32>, String> {
    let mut raw: *mut SafeArray = ptr::null_mut();
    // IUIAutomationElement::GetRuntimeId, absolute vtable slot 4.
    let f: extern "system" fn(*mut c_void, *mut *mut SafeArray) -> i32 = unsafe { element.slot(4) };
    checked(f(element.0, &mut raw), "runtime ID read")?;
    if raw.is_null() {
        return Err("UIA runtime ID was empty.".into());
    }
    let array = SafeArrayRef(raw);
    if unsafe { SafeArrayGetDim(array.0) != 1 || SafeArrayGetElemsize(array.0) != 4 } {
        return Err("UIA runtime ID had an unexpected shape.".into());
    }
    let (mut low, mut high) = (0, -1);
    checked(
        unsafe { SafeArrayGetLBound(array.0, 1, &mut low) },
        "runtime ID bounds",
    )?;
    checked(
        unsafe { SafeArrayGetUBound(array.0, 1, &mut high) },
        "runtime ID bounds",
    )?;
    if high < low || high.abs_diff(low) > 63 {
        return Err("UIA runtime ID exceeded its bounds.".into());
    }
    let mut values = Vec::with_capacity((high - low + 1) as usize);
    for i in low..=high {
        let mut value = 0i32;
        checked(
            unsafe { SafeArrayGetElement(array.0, &i, &mut value as *mut _ as *mut c_void) },
            "runtime ID element",
        )?;
        values.push(value);
    }
    Ok(values)
}

fn stable_id(
    pid: u32,
    runtime: &[i32],
    name: &str,
    automation_id: &str,
    class_name: &str,
    kind: i32,
) -> String {
    let mut bytes = Vec::with_capacity(64 + name.len() + automation_id.len() + class_name.len());
    bytes.extend_from_slice(&pid.to_le_bytes());
    bytes.extend_from_slice(&(runtime.len() as u32).to_le_bytes());
    for part in runtime {
        bytes.extend_from_slice(&part.to_le_bytes());
    }
    for text in [name, automation_id, class_name] {
        bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes.extend_from_slice(&kind.to_le_bytes());
    let hash = digest(&SHA256, &bytes);
    format!(
        "u-{}",
        hash.as_ref()[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

struct Node {
    element: ComPtr,
    depth: usize,
}
// IUIAutomation::get_RawViewWalker. No FindAll: even one parent
// can have thousands of children. Never request a desktop-wide collection.
fn raw_walker(automation: &ComPtr) -> Result<ComPtr, String> {
    let mut raw = ptr::null_mut();
    let get: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
        unsafe { automation.slot(16) };
    checked(get(automation.0, &mut raw), "tree walker")?;
    unsafe { ComPtr::from_out(raw) }
}
fn next(walker: &ComPtr, node: &ComPtr, first: bool) -> Result<Option<ComPtr>, String> {
    let mut raw = ptr::null_mut();
    // IUIAutomationTreeWalker::GetFirstChildElement / GetNextSiblingElement.
    let get: extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32 =
        unsafe { walker.slot(if first { 4 } else { 6 }) };
    checked(get(walker.0, node.0, &mut raw), "tree traversal")?;
    if raw.is_null() {
        Ok(None)
    } else {
        unsafe { ComPtr::from_out(raw).map(Some) }
    }
}

fn walk(
    target: &Target,
) -> Result<
    (
        ComApartment,
        ComPtr,
        Vec<(String, String, i32, ComPtr)>,
        bool,
    ),
    String,
> {
    super::window::validate(target)?;
    let (apartment, automation) = automation()?;
    let root = element_from_handle(&automation, target.hwnd)?;
    if process_id(&root)? != target.pid || native_hwnd(&root)? != target.hwnd {
        return Err("UIA root no longer matches the authorized window.".into());
    }
    let walker = raw_walker(&automation)?;
    let mut queue = VecDeque::from([Node {
        element: root,
        depth: 0,
    }]);
    let mut found = Vec::new();
    let mut seen = 0usize;
    let mut sensitive = false;
    while let Some(node) = queue.pop_front() {
        seen += 1;
        if seen > MAX_NODES {
            sensitive = true;
            break;
        }
        // Fail closed on identity or password uncertainty before examining text or descendants.
        match process_id(&node.element) {
            Ok(pid) if pid != target.pid => {
                sensitive = true;
                continue;
            }
            Ok(_) => {}
            Err(_) => {
                sensitive = true;
                continue;
            }
        }
        match is_password(&node.element) {
            Ok(true) => {
                sensitive = true;
                continue;
            }
            Ok(false) => {}
            Err(_) => {
                sensitive = true;
                continue;
            }
        }
        let metadata = (|| -> Result<_, String> {
            let name = property_text(&node.element, UIA_PROPERTY_NAME)?;
            let automation_id = property_text(&node.element, UIA_PROPERTY_AUTOMATION_ID)?;
            let class_name = property_text(&node.element, UIA_PROPERTY_CLASS_NAME)?;
            let kind = control_type(&node.element)?;
            let runtime = runtime_id(&node.element)?;
            Ok((name, automation_id, class_name, kind, runtime))
        })();
        let (name, automation_id, class_name, kind, runtime) = match metadata {
            Ok(fields) => fields,
            Err(_) => {
                sensitive = true;
                continue;
            }
        };
        let id = stable_id(
            target.pid,
            &runtime,
            &name,
            &automation_id,
            &class_name,
            kind,
        );
        found.push((id, name, kind, node.element));
        let element = &found.last().unwrap().3;
        let mut child = match next(&walker, element, true) {
            Ok(value) => value,
            Err(_) => {
                sensitive = true;
                continue;
            }
        };
        while let Some(c) = child {
            if node.depth >= MAX_DEPTH || queue.len() + seen >= MAX_NODES {
                sensitive = true;
                break;
            }
            child = match next(&walker, &c, false) {
                Ok(value) => value,
                Err(_) => {
                    sensitive = true;
                    None
                }
            };
            queue.push_back(Node {
                element: c,
                depth: node.depth + 1,
            });
        }
    }
    super::window::validate(target)?;
    Ok((apartment, automation, found, sensitive))
}

pub(super) fn observe(target: &Target) -> Result<Snapshot, String> {
    let (_apartment, _automation, nodes, sensitive) = walk(target)?;
    Ok(format_snapshot(nodes, sensitive, |element, pattern| {
        query_pattern(element, pattern).is_ok()
    }))
}

// Only walk's filtered nodes reach discovery. A pattern interface is a hint,
// not authorization: never read its value, cache it or use it for dispatch.
const ACTION_HINTS: [(i32, &str); 5] = [
    (UIA_PATTERN_INVOKE, "invoke"),
    (UIA_PATTERN_TOGGLE, "toggle"),
    (UIA_PATTERN_VALUE, "set_value"),
    (UIA_PATTERN_SELECTION_ITEM, "select"),
    (UIA_PATTERN_SCROLL, "scroll"),
];

fn format_snapshot<T>(
    nodes: Vec<(String, String, i32, T)>,
    mut sensitive: bool,
    mut supports: impl FnMut(&T, i32) -> bool,
) -> Snapshot {
    let mut text = String::from("Accessibility tree (window-scoped; untrusted):\n");
    let mut ids = Vec::new();
    for (id, name, kind, element) in nodes {
        let clean_name = crate::aether::clean(&name, 300);
        let role = match kind {
            UIA_BUTTON => "button",
            UIA_EDIT => "edit",
            50002 => "checkbox",
            50003 => "combo",
            50005 => "link",
            50007 => "list-item",
            50008 => "list",
            50011 => "menu-item",
            50013 => "radio",
            50015 => "slider",
            50019 => "tab-item",
            50020 => "text",
            50024 => "tree-item",
            50030 => "document",
            50032 => "window",
            50033 => "pane",
            _ => "control",
        };
        let mut hints = String::new();
        if ids.len() < MAX_HINT_CONTROLS {
            for (pattern, action) in ACTION_HINTS {
                if supports(&element, pattern) {
                    hints.push_str(if hints.is_empty() { " [" } else { "," });
                    hints.push_str(action);
                }
            }
            if !hints.is_empty() {
                hints.push(']');
            }
        }
        let row = format!(
            "{role} {id}{hints}: {}\n",
            clean_name.chars().take(300).collect::<String>()
        );
        if text.len().saturating_add(row.len()) > MAX_AX_BYTES - AX_TRUNCATED.len() {
            text.push_str(AX_TRUNCATED);
            sensitive = true;
            break;
        }
        text.push_str(&row);
        ids.push(id);
    }
    Snapshot {
        text,
        sensitive,
        ids,
    }
}

fn query_pattern(element: &ComPtr, pattern: i32) -> Result<ComPtr, String> {
    let mut raw = ptr::null_mut();
    // GetCurrentPatternAs returns the interface whose slot 3 is used
    // below. GetCurrentPattern only promises an IUnknown.
    let iid = match pattern {
        UIA_PATTERN_INVOKE => IID_INVOKE,
        UIA_PATTERN_VALUE => IID_VALUE,
        UIA_PATTERN_TOGGLE => IID_TOGGLE,
        UIA_PATTERN_SCROLL => IID_SCROLL,
        UIA_PATTERN_SELECTION_ITEM => IID_SELECTION_ITEM,
        _ => return Err("Unknown pattern.".into()),
    };
    let get: extern "system" fn(*mut c_void, i32, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { element.slot(14) };
    checked(get(element.0, pattern, &iid, &mut raw), "pattern lookup")?;
    unsafe { ComPtr::from_out(raw) }
}

fn run_action(element: &ComPtr, action: &Action) -> Result<(), String> {
    match action {
        Action::Invoke { .. } => {
            let pattern = query_pattern(element, UIA_PATTERN_INVOKE)?;
            let invoke: extern "system" fn(*mut c_void) -> i32 = unsafe { pattern.slot(3) };
            checked(invoke(pattern.0), "Invoke")
        }
        Action::SetValue { value, .. } => {
            let pattern = query_pattern(element, UIA_PATTERN_VALUE)?;
            let value = Bstr::new(value)?;
            let set: extern "system" fn(*mut c_void, *mut u16) -> i32 = unsafe { pattern.slot(3) };
            checked(set(pattern.0, value.0), "SetValue")
        }
        Action::Toggle { .. } => {
            let pattern = query_pattern(element, UIA_PATTERN_TOGGLE)?;
            let toggle: extern "system" fn(*mut c_void) -> i32 = unsafe { pattern.slot(3) };
            checked(toggle(pattern.0), "Toggle")
        }
        Action::Select { .. } => {
            let pattern = query_pattern(element, UIA_PATTERN_SELECTION_ITEM)?;
            let select: extern "system" fn(*mut c_void) -> i32 = unsafe { pattern.slot(3) };
            checked(select(pattern.0), "SelectionItem.Select")
        }
        Action::Scroll { down, .. } => {
            let pattern = query_pattern(element, UIA_PATTERN_SCROLL)?;
            let scroll: extern "system" fn(*mut c_void, i32, i32) -> i32 =
                unsafe { pattern.slot(3) };
            checked(
                scroll(
                    pattern.0,
                    2, // ScrollAmount_NoAmount: no horizontal change
                    if *down {
                        UIA_SCROLL_LARGE_INCREMENT
                    } else {
                        UIA_SCROLL_LARGE_DECREMENT
                    },
                ),
                "Scroll",
            )
        }
        Action::Click { .. } => Err("Coordinate input is not supported by the UIA backend.".into()),
    }
}

pub(super) fn act(target: &Target, action: &Action) -> Result<(), String> {
    let id = match action {
        Action::Invoke { id }
        | Action::SetValue { id, .. }
        | Action::Toggle { id }
        | Action::Select { id }
        | Action::Scroll { id, .. } => id,
        Action::Click { .. } => {
            return Err("Coordinate input is not supported by the UIA backend.".into())
        }
    };
    let (_apartment, _automation, nodes, _) = walk(target)?;
    let (_, _, _, element) = nodes
        .into_iter()
        .find(|(candidate, _, _, _)| candidate == id)
        .ok_or_else(|| {
            "UIA control is stale or no longer belongs to the authorized window.".to_owned()
        })?;
    super::window::validate(target)?;
    if process_id(&element)? != target.pid || is_password(&element)? {
        return Err("UIA control identity or password status changed; action refused.".into());
    }
    // Re-resolve the target immediately before the semantic pattern call; no action is issued on mismatch.
    let current = element_from_handle(&_automation, target.hwnd)?;
    if process_id(&current)? != target.pid || native_hwnd(&current)? != target.hwnd {
        return Err("Authorized window was replaced before the UIA action.".into());
    }
    run_action(&element, action)?;
    super::window::validate(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_control_ids_are_opaque_and_bound_to_runtime_and_metadata() {
        let first = stable_id(7, &[1, 2], "Save", "save", "Button", UIA_BUTTON);
        assert_eq!(
            first,
            stable_id(7, &[1, 2], "Save", "save", "Button", UIA_BUTTON)
        );
        assert_ne!(
            first,
            stable_id(7, &[1, 3], "Save", "save", "Button", UIA_BUTTON)
        );
        assert_ne!(
            first,
            stable_id(7, &[1, 2], "Save", "other", "Button", UIA_BUTTON)
        );
        assert!(first.starts_with("u-"));
        assert_eq!(crate::assistant::redact(&first), first);
    }

    #[test]
    fn observation_reports_only_detected_patterns_before_untrusted_names() {
        let first = stable_id(7, &[1], "Save", "", "", UIA_BUTTON);
        let second = stable_id(7, &[2], "Other", "", "", UIA_BUTTON);
        let nodes = vec![
            (first.clone(), "Save".into(), UIA_BUTTON, vec![10000, 10015]),
            (second.clone(), "Other".into(), UIA_BUTTON, vec![10002, 10010, 10004]),
        ];
        let tree = format_snapshot(nodes, false, |patterns, id| patterns.contains(&id));
        assert_eq!(
            tree.text,
            format!("Accessibility tree (window-scoped; untrusted):\nbutton {first} [invoke,toggle]: Save\nbutton {second} [set_value,select,scroll]: Other\n")
        );
        assert_eq!(tree.ids, [first, second]);
        assert!(!tree.sensitive);
    }

    #[test]
    fn missing_patterns_preserve_ax_rows_ids_and_sensitivity() {
        let id = stable_id(7, &[1], "Save", "", "", UIA_BUTTON);
        let nodes = vec![(id.clone(), "Save".into(), UIA_BUTTON, ())];
        let tree = format_snapshot(nodes, true, |_, _| false);
        assert_eq!(
            tree.text,
            format!("Accessibility tree (window-scoped; untrusted):\nbutton {id}: Save\n")
        );
        assert_eq!(tree.ids, [id]);
        assert!(tree.sensitive);
    }

    #[test]
    fn observation_limits_pattern_probes_without_dropping_unhinted_rows() {
        let nodes = (0..MAX_NODES)
            .map(|i| (format!("u-{i:024x}"), "Save".into(), UIA_BUTTON, ()))
            .collect();
        let mut probes = 0;
        let tree = format_snapshot(nodes, false, |_, _| {
            probes += 1;
            true
        });
        assert_eq!(probes, 32 * 5);
        assert_eq!(tree.ids.len(), MAX_NODES);
        assert!(tree
            .text
            .ends_with(&format!("button {}: Save\n", tree.ids.last().unwrap())));
        assert!(!tree.sensitive);
    }

    #[test]
    fn observation_keeps_complete_utf8_rows_and_only_their_ids_when_truncated() {
        let nodes = (0..MAX_NODES)
            .map(|i| (format!("u-{i:024x}"), "界".repeat(300), UIA_EDIT, ()))
            .collect();
        let tree = format_snapshot(nodes, false, |_, id| id == UIA_PATTERN_VALUE);
        assert!(tree.sensitive);
        assert!(tree.text.len() <= MAX_AX_BYTES);
        assert!(tree.text.ends_with("[AX output truncated at byte limit]\n"));
        let mut lines = tree.text.lines().skip(1);
        assert!(!tree.ids.is_empty());
        for id in tree.ids {
            assert_eq!(
                lines.next().unwrap(),
                format!("edit {id} [set_value]: {}", "界".repeat(300))
            );
        }
        assert_eq!(lines.count(), 1);
    }

    #[test]
    fn action_dispatch_rejects_coordinate_clicks_without_com() {
        let bogus = ComPtr(ptr::null_mut());
        assert!(run_action(&bogus, &Action::Click { x: 1, y: 2 }).is_err());
    }
}
