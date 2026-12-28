use super::*;

fn evidence(name: &str, bytes: &[u8]) -> super::super::evidence::FileEvidence {
    super::super::evidence::FileEvidence {
        name: name.into(),
        bytes: bytes.len() as u64,
        sha256: aether_run::sha256(bytes),
        smoke: CheckStatus::FormatOnly,
        tested_on: None,
    }
}

#[test]
fn recheck_distinguishes_match_modification_missing_and_extra_without_opening_unknown_content() {
    let root = std::env::temp_dir().join(format!("compute-local-files-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("aether-tui"), b"binary").unwrap();
    fs::write(root.join("aether-observer"), b"changed").unwrap();
    fs::write(root.join("unexpected-secret-looking-name"), b"never display this").unwrap();
    let known = vec!["aether-tui".into(), "aether-observer".into(), "agent-radar-history".into()];
    let expected = vec![evidence("aether-tui", b"binary"), evidence("aether-observer", b"binary")];
    let found = inspect_directory(&root, Platform::LinuxX64, &known, &expected);
    assert_eq!(found[0].1, FileState::Match);
    assert_eq!(found[1].1, FileState::Modified);
    assert_eq!(found[2].1, FileState::Missing);
    assert!(found.iter().any(|(_, state, _)| *state == FileState::Extra));
    let text = format!("{found:?}");
    assert!(!text.contains("unexpected-secret-looking-name"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn complete_private_copy_requires_all_unique_hashes_and_no_extra_files() {
    let root = std::env::temp_dir().join(format!("compute-local-copy-{}", uuid::Uuid::new_v4().simple()));
    let folder = root.join("run-windows");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&folder).unwrap();
    let mut expected = Vec::new();
    for name in Platform::WindowsX64.output_names() {
        let bytes = name.as_bytes();
        fs::write(folder.join(&name), bytes).unwrap();
        expected.push(evidence(&name, bytes));
    }
    assert!(complete_private_copy(&root, &folder, Platform::WindowsX64, &expected));

    fs::write(folder.join("extra"), b"extra").unwrap();
    assert!(!complete_private_copy(&root, &folder, Platform::WindowsX64, &expected));
    fs::remove_file(folder.join("extra")).unwrap();

    fs::remove_file(folder.join(&expected[0].name)).unwrap();
    assert!(!complete_private_copy(&root, &folder, Platform::WindowsX64, &expected));
    fs::write(folder.join(&expected[0].name), expected[0].name.as_bytes()).unwrap();

    expected.pop();
    assert!(!complete_private_copy(&root, &folder, Platform::WindowsX64, &expected));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn complete_private_copy_rejects_modified_bytes() {
    let root = std::env::temp_dir().join(format!("compute-local-copy-{}", uuid::Uuid::new_v4().simple()));
    let folder = root.join("run-linux");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&folder).unwrap();
    let mut expected = Vec::new();
    for name in Platform::LinuxX64.output_names() {
        let bytes = name.as_bytes();
        fs::write(folder.join(&name), bytes).unwrap();
        expected.push(evidence(&name, bytes));
    }
    fs::write(folder.join(&expected[0].name), b"changed").unwrap();
    assert!(!complete_private_copy(&root, &folder, Platform::LinuxX64, &expected));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn static_evidence_is_never_described_as_a_runtime_smoke() {
    let item = evidence("aether-tui", b"binary");
    let states = inspect_directory(
        Path::new("absent"), Platform::LinuxX64, &["aether-tui".into()], &[item],
    );
    assert_eq!(states[0].2, SmokeState::Static);
}

#[test]
fn runtime_smoke_is_not_carried_across_platforms() {
    let mut item = evidence("aether-tui", b"binary");
    item.smoke = CheckStatus::Passed;
    item.tested_on = Some(Platform::WindowsX64);
    let states = inspect_directory(
        Path::new("absent"), Platform::LinuxX64, &["aether-tui".into()], &[item],
    );
    assert_eq!(states[0].2, SmokeState::NotRun);
}

#[cfg(unix)]
#[test]
fn a_symlink_is_unsafe_even_when_its_target_has_the_expected_digest() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("compute-local-link-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("target"), b"binary").unwrap();
    symlink(root.join("target"), root.join("aether-tui")).unwrap();
    let expected = [evidence("aether-tui", b"binary")];
    let found = inspect_directory(&root, Platform::LinuxX64, &["aether-tui".into()], &expected);
    assert_eq!(found[0].1, FileState::Unsafe);
    let _ = fs::remove_dir_all(root);
}
