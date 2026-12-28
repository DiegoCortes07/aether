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

#[test]
fn archive_preflight_requires_known_space_for_both_copies_and_reserve() {
    assert!(!enough_free_space(None));
    assert!(!enough_free_space(Some(REQUIRED_SPACE_MB - 1)));
    assert!(enough_free_space(Some(REQUIRED_SPACE_MB)));
    assert!(enough_free_space(Some(REQUIRED_SPACE_MB + 1)));
}

#[test]
fn destination_must_be_a_direct_child_of_the_trusted_root() {
    let root = Path::new("/trusted/compute");
    assert!(direct_child(root, &root.join("run-win-1")));
    assert!(!direct_child(root, root));
    assert!(!direct_child(root, &root.join("..")));
    assert!(!direct_child(root, &root.join("nested/run-win-1")));
    assert!(!direct_child(root, &root.parent().unwrap().join("elsewhere")));
}

#[test]
fn stream_io_error_is_reported_without_accepting_a_partial_archive() {
    struct Fails;
    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "fixture"))
        }
    }
    let mut output = Vec::new();
    assert_eq!(copy_capped(&mut Fails, &mut output, 8), Err("Artifact download failed."));
    assert!(output.is_empty());
}

#[test]
fn destination_io_error_is_reported_for_immediate_child_termination() {
    struct Fails;
    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::Other, "fixture"))
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    let mut input = &b"archive"[..];
    assert_eq!(copy_capped(&mut input, &mut Fails, 8), Err("Could not save artifact."));
}

#[test]
fn a_replaced_temp_path_is_never_removed_by_cleanup() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().simple().to_string());
    super::super::store::private_dir(&root).unwrap();
    let path = temp_path(&root);
    let original = create_private(&path).unwrap();
    let held = root.join("held");
    fs::rename(&path, &held).unwrap();
    let replacement = create_private(&path).unwrap();
    remove_if_same(&path, &original);
    assert!(super::super::private::same_file(&path, &replacement));
    remove_if_same(&path, &replacement);
    drop((original, replacement));
    assert!(!path.exists());
    fs::remove_file(held).unwrap();
    fs::remove_dir(root).unwrap();
}
