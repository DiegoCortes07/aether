use super::*;

#[test]
fn slug_is_exactly_two_safe_components() {
    assert!(safe_slug("owner/repo-name"));
    assert!(!safe_slug("../repo"));
    assert!(!safe_slug("owner/repo/extra"));
    assert!(!safe_slug("owner/repo?query"));
}

#[test]
fn stream_cap_rejects_oversize_without_retaining_extra_bytes() {
    struct Repeated { remaining: usize }
    impl Read for Repeated {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            let count = self.remaining.min(output.len());
            output[..count].fill(b'x');
            self.remaining -= count;
            Ok(count)
        }
    }
    let mut input = Repeated { remaining: 9 };
    let mut output = Vec::new();
    assert_eq!(copy_capped(&mut input, &mut output, 8), Err("Artifact exceeds size limit."));
    assert_eq!(output.len(), 8);
}
