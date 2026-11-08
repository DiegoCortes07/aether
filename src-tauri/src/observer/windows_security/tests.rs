use super::*;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetSecurityDescriptorOwner(sd: *const c_void, owner: *mut *mut c_void,
        defaulted: *mut i32) -> i32;
    fn GetSecurityDescriptorDacl(sd: *const c_void, present: *mut i32,
        acl: *mut *mut c_void, defaulted: *mut i32) -> i32;
    fn GetSecurityDescriptorControl(sd: *const c_void, control: *mut u16,
        revision: *mut u32) -> i32;
    fn GetAce(acl: *const c_void, index: u32, ace: *mut *mut c_void) -> i32;
    fn EqualSid(a: *const c_void, b: *const c_void) -> i32;
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> i32;
}

#[test]
fn self_requery_matches_and_zero_pid_fails_closed() {
    let current = ProcessIdentity::current().unwrap();
    let again = ProcessIdentity::query(std::process::id()).unwrap();
    assert!(current.same_user(&again));
    assert!(ProcessIdentity::query(0).is_err());
}

#[test]
fn descriptor_has_only_protected_explicit_current_user_rights() {
    let descriptor = PrivatePipeDescriptor::current_user().unwrap();
    // Native ABI ACL: revision/u8, reserved/u8, size/u16, count/u16, reserved/u16.
    unsafe {
        let (mut control, mut revision) = (0, 0);
        assert_ne!(GetSecurityDescriptorControl(descriptor.as_ptr(), &mut control, &mut revision), 0);
        assert_eq!(revision, 1);
        assert_ne!(control & 0x1000, 0); // SE_DACL_PROTECTED
        assert_ne!(control & 0x8000, 0); // SE_SELF_RELATIVE
        let (mut present, mut defaulted, mut acl) = (0, 0, std::ptr::null_mut());
        assert_ne!(GetSecurityDescriptorDacl(descriptor.as_ptr(), &mut present, &mut acl, &mut defaulted), 0);
        assert_ne!(present, 0);
        assert_eq!(defaulted, 0);
        assert!(!acl.is_null());
        assert_eq!(std::ptr::read_unaligned(acl.cast::<u8>().add(4).cast::<u16>()), 1);
        let mut ace = std::ptr::null_mut();
        assert_ne!(GetAce(acl, 0, &mut ace), 0);
        assert!(!ace.is_null());
        let bytes = ace.cast::<u8>();
        assert_eq!(*bytes, 0); // ACCESS_ALLOWED_ACE_TYPE
        assert_eq!(*bytes.add(1), 0); // No inheritance flags.
        assert_eq!(std::ptr::read_unaligned(bytes.add(4).cast::<u32>()), PIPE_ACCESS_MASK);
        assert_eq!(PIPE_ACCESS_MASK, 0x0012_0087);
        // Requery the public OS identity to inspect the ACE SID, not private storage.
        let process = OpenProcess(0x1000, 0, std::process::id());
        assert!(!process.is_null());
        let process = OwnedHandle::from_raw_handle(process);
        let mut token = std::ptr::null_mut();
        assert_ne!(OpenProcessToken(process.as_raw_handle(), 8, &mut token), 0);
        let token = OwnedHandle::from_raw_handle(token);
        let mut words = [0usize; 128];
        let mut length = 0;
        assert_ne!(GetTokenInformation(token.as_raw_handle(), 1, words.as_mut_ptr().cast(),
            std::mem::size_of_val(&words) as u32, &mut length), 0);
        let sid = (*words.as_ptr().cast::<TokenUser>()).sid;
        let (mut owner, mut owner_defaulted) = (std::ptr::null_mut(), 0);
        assert_ne!(GetSecurityDescriptorOwner(descriptor.as_ptr(), &mut owner, &mut owner_defaulted), 0);
        assert_eq!(owner_defaulted, 0);
        assert!(!owner.is_null());
        assert_ne!(EqualSid(owner, sid), 0);
        assert_ne!(EqualSid(bytes.add(8).cast(), sid), 0);
        let text: Vec<u16> = "S-1-1-0\0".encode_utf16().collect();
        let mut everyone = LocalAllocation(std::ptr::null_mut());
        assert_ne!(ConvertStringSidToSidW(text.as_ptr(), &mut everyone.0), 0);
        assert_eq!(EqualSid(bytes.add(8).cast(), everyone.0), 0);
    }
}

#[test]
fn owned_resources_can_be_repeatedly_released() {
    // Bounded local exercise, not a flaky process-wide handle-count assertion.
    for _ in 0..16 {
        let identity = ProcessIdentity::current().unwrap();
        let descriptor = PrivatePipeDescriptor::current_user().unwrap();
        drop(descriptor);
        drop(identity);
    }
}
