use super::*;

#[test]
fn overlap_reports_equal_parent_and_child_paths() {
    let returned = ["src/app.rs".to_owned(), "assets/logo.png".to_owned()];
    let local = [
        LocalPath { path: "src".into(), kind: "cambiado" },
        LocalPath { path: "assets/local.txt".into(), kind: "nuevo" },
        LocalPath { path: "assets/ignored/".into(), kind: "ignorado" },
    ];
    assert_eq!(overlaps(&returned, &local), vec![
        ("src/app.rs".to_owned(), LocalPath { path: "src".into(), kind: "cambiado" }),
    ]);
    let windows_case = [LocalPath { path: "SRC".into(), kind: "cambiado" }];
    assert_eq!(overlaps(&["src/Main.rs".into()], &windows_case).len(), 1);
    let ignored_folder = [LocalPath { path: "vendor/".into(), kind: "ignorado" }];
    assert_eq!(overlaps(&["vendor/pkg/file.rs".into()], &ignored_folder).len(), 1);
}

#[test]
fn raw_delta_parser_keeps_deletions_and_rejects_links_and_gitlinks() {
    let blob = "a".repeat(40);
    let deleted = format!(":100644 000000 {blob} {} D\0old.txt\0", "0".repeat(40));
    let changes = parse_raw_delta(&deleted).unwrap();
    assert_eq!(changes, vec![Delta { path: "old.txt".into(), old_mode: "100644".into(), new_mode: "000000".into(), new_oid: None }]);

    for mode in ["120000", "160000"] {
        let unsafe_delta = format!(":{mode} 100644 {blob} {blob} M\0linked\0");
        assert!(parse_raw_delta(&unsafe_delta).is_err());
    }
    assert!(parse_raw_delta(":100644 100644 a b M\0truncated").is_err());
    assert!(parse_raw_delta(":100644 100644 a b M\0name\0\0").is_err());
}

#[test]
fn porcelain_snapshot_fails_closed_on_ambiguous_rename_and_marks_ignored_paths() {
    let simple = b" M src/main.rs\0?? new.txt\0!! target/\0";
    assert_eq!(parse_porcelain(simple).unwrap(), vec![
        LocalPath { path: "new.txt".into(), kind: "nuevo" },
        LocalPath { path: "src/main.rs".into(), kind: "cambiado" },
        LocalPath { path: "target/".into(), kind: "ignorado" },
    ]);
    assert!(parse_porcelain(b"R  old.rs\0new.rs\0").is_err());
    assert!(parse_porcelain(b"?? bad\0trailing").is_err());
    assert!(parse_porcelain(b"?? ../escape\0").is_err());
    assert!(parse_porcelain(b"?? C:\\outside\0").is_err());
    assert!(parse_porcelain(b"?? CON.txt\0").is_err());
    assert!(parse_porcelain(b"?? trailing. \0").is_err());
    assert!(parse_porcelain(b"?? file\0\0").is_err());
}

#[test]
fn bundle_delta_requires_exact_one_parent_and_changed_file_count() {
    let commit = "a".repeat(40);
    let base = "b".repeat(40);
    let one = format!("{commit} {base}\n");
    assert!(check_parent_line(&one, &commit, &base).is_ok());
    let merge = format!("{commit} {base} {}\n", "c".repeat(40));
    assert!(check_parent_line(&merge, &commit, &base).is_err());
    assert!(check_parent_line(&format!("{commit} {}\n", "c".repeat(40)), &commit, &base).is_err());
}

struct BinaryBlob(Vec<u8>);
impl crate::aether::workspace::Runner for BinaryBlob {
    fn run(&self, _: &str, _: &[String], _: &std::path::Path) -> Result<(i32, String), String> {
        panic!("quarantine blob test must not use general process execution")
    }
    fn compute_quarantine_blob(&self, _: &std::path::Path, _: &str) -> Result<Vec<u8>, String> {
        Ok(self.0.clone())
    }
}

#[test]
fn blob_validation_preserves_binary_bytes_and_rejects_wrong_size_or_private_key() {
    let blob = BinaryBlob(vec![0, 0xff, 0x7f, 1]);
    assert_eq!(inspect_blob(&blob, Path::new("quarantine"), &"a".repeat(40), 4).unwrap(), blob.0);
    assert!(inspect_blob(&blob, Path::new("quarantine"), &"a".repeat(40), 5).is_err());

    let secret = BinaryBlob(b"-----BEGIN RSA PRIVATE KEY-----\nno\n-----END RSA PRIVATE KEY-----\n".to_vec());
    assert!(inspect_blob(&secret, Path::new("quarantine"), &"b".repeat(40), secret.0.len() as u64).is_err());
}

#[test]
fn pack_header_rejects_wrong_magic_versions_empty_and_excessive_objects() {
    let mut pack = vec![0u8; 32];
    pack[..4].copy_from_slice(b"PACK");
    pack[4..8].copy_from_slice(&2u32.to_be_bytes());
    pack[8..12].copy_from_slice(&1u32.to_be_bytes());
    assert!(validate_pack_header(&pack).is_ok());
    pack[0] = b'X';
    assert!(validate_pack_header(&pack).is_err());
    pack[0] = b'P';
    pack[4..8].copy_from_slice(&9u32.to_be_bytes());
    assert!(validate_pack_header(&pack).is_err());
    pack[4..8].copy_from_slice(&2u32.to_be_bytes());
    pack[8..12].copy_from_slice(&0u32.to_be_bytes());
    assert!(validate_pack_header(&pack).is_err());
    pack[8..12].copy_from_slice(&100_001u32.to_be_bytes());
    assert!(validate_pack_header(&pack).is_err());
}

#[test]
fn windows_bare_config_accepts_only_known_safe_core_keys() {
    let path = std::env::temp_dir().join(format!("aether-quarantine-config-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let config = path.join("config");
    std::fs::write(&config, b"[core]\nrepositoryformatversion = 0\nfilemode = false\nignorecase = true\nsymlinks = true\nbare = true\n").unwrap();
    assert!(safe_config(&config));
    std::fs::write(&config, b"[core]\nrepositoryformatversion = 0\nbare = true\n[filter \"evil\"]\nsmudge = run\n").unwrap();
    assert!(!safe_config(&config));
    let _ = std::fs::remove_file(config);
    let _ = std::fs::remove_dir(path);
}

struct IndexingRunner { trailer: String }
impl crate::aether::workspace::Runner for IndexingRunner {
    fn run(&self, _: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
        assert!(!args.iter().any(|arg| arg == "--"));
        if args.iter().any(|arg| arg == "--verify") { return Ok((0, String::new())); }
        let pack = Path::new(args.last().ok_or("missing pack path")?);
        std::fs::write(pack.with_extension("idx"), b"private-index").map_err(|e| e.to_string())?;
        Ok((0, self.trailer.clone()))
    }
}

#[test]
fn pack_is_named_by_verified_trailer_and_replay_refuses_extra_files() {
    let root = std::env::temp_dir().join(format!("aether-quarantine-pack-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("objects/pack")).unwrap();
    let trailer = "12".repeat(20);
    let runner = IndexingRunner { trailer: trailer.clone() };
    let git_dir = root.clone();
    let bytes = {
        let mut value = vec![0u8; 32];
        value[..4].copy_from_slice(b"PACK");
        value[4..8].copy_from_slice(&2u32.to_be_bytes());
        value[8..12].copy_from_slice(&1u32.to_be_bytes());
        value[12..].fill(0x12);
        value
    };
    let digest = aether_run::sha256(&bytes);
    let pack = root.join("objects/pack").join(format!("pack-{trailer}.pack"));
    let idx = pack.with_extension("idx");
    prepare_or_verify_pack(&runner, &git_dir, &pack, &idx, &bytes, &digest, &trailer).unwrap();
    prepare_or_verify_pack(&runner, &git_dir, &pack, &idx, &bytes, &digest, &trailer).unwrap();
    std::fs::write(root.join("objects/pack/extra.pack"), b"unexpected").unwrap();
    assert!(prepare_or_verify_pack(&runner, &git_dir, &pack, &idx, &bytes, &digest, &trailer).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_result_must_be_inside_the_received_index_not_just_a_local_alternate() {
    let mut idx = vec![0u8; 8 + 256 * 4];
    idx[0..4].copy_from_slice(b"\xfftOc");
    idx[4..8].copy_from_slice(&2u32.to_be_bytes());
    idx[1028..1032].copy_from_slice(&1u32.to_be_bytes());
    idx.extend([0xaf;20]);
    idx.extend([0;48]);
    assert!(index_contains(&idx, &"af".repeat(20)));
    assert!(!index_contains(&idx, &"a1".repeat(20)));
    assert!(!index_contains(&idx[..1032], &"af".repeat(20)));
    idx[1028..1032].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(!index_contains(&idx, &"af".repeat(20)));
}
