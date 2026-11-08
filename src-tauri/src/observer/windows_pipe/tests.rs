use super::*;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicUsize, Ordering};

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

#[test]
fn private_endpoint_metadata_collision_and_drop_rebind() {
    let name = label();
    let endpoint = LocalPipeEndpoint::create(&name).unwrap();
    endpoint.validate_metadata().unwrap();
    assert!(!endpoint.borrowed_handle().as_raw_handle().is_null());
    assert!(LocalPipeEndpoint::create(&name).is_err());
    drop(endpoint);
    LocalPipeEndpoint::create(&name).unwrap().validate_metadata().unwrap();
    LocalPipeEndpoint::create(&"a".repeat(96)).unwrap();
}

#[test]
fn invalid_labels_are_rejected_before_creation() {
    for name in ["", "a/b", "a\\b", "a\0b", "a b", "é", "a_b", "a.b",
        "\\\\remote\\pipe\\x", "\\\\.\\pipe\\aether-observer-x", &"a".repeat(97)] {
        let error = LocalPipeEndpoint::create(name).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "invalid observer pipe label");
    }
}

#[test]
fn native_permissive_and_default_descriptors_are_rejected() {
    use super::super::windows_security::validate_pipe_metadata;
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16,
            revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn LocalFree(memory: *mut c_void) -> *mut c_void; }
    // Test-only raw creation: no public arbitrary-handle endpoint constructor.
    for sddl in [None, Some("D:P(A;;GA;;;WD)")] {
        let mut descriptor = std::ptr::null_mut();
        if let Some(sddl) = sddl {
            let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            assert_ne!(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) }, 0);
        }
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor, inherit: 0 };
        let name: Vec<u16> = format!("\\\\.\\pipe\\aether-observer-{}\0", label()).encode_utf16().collect();
        let raw = unsafe { CreateNamedPipeW(name.as_ptr(), OPEN_MODE, PIPE_MODE, 255,
            4096, 4096, 0, if descriptor.is_null() { std::ptr::null_mut() } else { &mut attributes }) };
        if !descriptor.is_null() { unsafe { LocalFree(descriptor); } }
        assert_ne!(raw, INVALID_HANDLE);
        let pipe = unsafe { OwnedHandle::from_raw_handle(raw) };
        let error = validate_pipe_metadata(pipe.as_handle()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "observer pipe security rejected");
    }
}
