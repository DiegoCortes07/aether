use super::*;
use std::{os::unix::fs::PermissionsExt, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

#[test]
fn oversized_blobs_and_repeated_expansion_are_rejected_before_checkout() {
    let record = |size: u64, name: &str| {
        format!("100644 blob {} {size:>7}\t{name}\0", "a".repeat(40))
    };
    let largest = record(source_guard::MAX_SOURCE_FILE_BYTES, "name\tand spaces");
    assert!(check_tree(largest.as_bytes()).is_ok());
    let too_large = record(source_guard::MAX_SOURCE_FILE_BYTES + 1, "large");
    assert!(check_tree(too_large.as_bytes()).is_err());
    let repeated = (0..9).map(|n| record(source_guard::MAX_SOURCE_FILE_BYTES, &n.to_string()))
        .collect::<String>();
    assert!(check_tree(repeated.as_bytes()).is_err());
    let deep = record(1, &format!("{}file", "part/".repeat(MAX_TREE_DEPTH + 1)));
    assert!(check_tree(deep.as_bytes()).is_err());
    assert!(check_tree(format!("120000 blob {} 4\tlink\0", "b".repeat(40)).as_bytes()).is_err());
}

#[test]
fn agent_source_screen_is_read_only_and_the_worker_checks_again_before_copying() {
    let root = Temp::new();
    let objects = root.0.join("objects");
    let pack = objects.join("pack/one.pack");
    fs::create_dir_all(pack.parent().unwrap()).unwrap();
    fs::write(&pack, b"1234").unwrap();
    assert!(inspect_object_files(&root.0, 4).is_ok());
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    let exact = root.0.join("exact");
    copy_objects(&objects, &exact, MAX_CHECKOUT_ENTRIES, 4).unwrap();
    assert_eq!(fs::read(exact.join("pack/one.pack")).unwrap(), b"1234");

    // The mirror changed after the advisory check. A signal from copying a
    // too-large pack could otherwise kill the supervisor itself.
    fs::write(&pack, b"12345").unwrap();
    let next = root.0.join("next");
    assert!(copy_objects(&objects, &next, MAX_CHECKOUT_ENTRIES, 4).is_err());
    assert!(!next.join("pack/one.pack").exists());
    assert!(inspect_object_files(&root.0, 4).is_err());
    let build = root.0.join("build");
    copy_regular_tree(&objects, &build, MAX_CHECKOUT_ENTRIES).unwrap();
    assert_eq!(fs::read(build.join("pack/one.pack")).unwrap(), b"12345");
    assert_eq!(fs::read(&pack).unwrap(), b"12345");
}

#[test]
fn agent_source_screen_rejects_objects_over_the_actual_unit_ceiling_and_links() {
    let root = Temp::new();
    let objects = root.0.join("objects");
    fs::create_dir(&objects).unwrap();
    let path = objects.join("oversize");
    let limit = crate::agent::MAX_LOG_BYTES;
    let file = fs::File::create(&path).unwrap();
    file.set_len(limit + 1).unwrap();
    assert!(inspect_object_files(&root.0, limit).is_err());
    file.set_len(limit).unwrap();
    assert!(inspect_object_files(&root.0, limit).is_ok());
    std::os::unix::fs::symlink(&path, objects.join("link")).unwrap();
    assert!(inspect_object_files(&root.0, limit).is_err());
}

#[test]
fn shared_git_runner_is_fixed_and_rejects_output_over_its_bound() {
    let root = Temp::new();
    let version = git_output(&root.0, &["--version"], 4096).unwrap();
    assert!(String::from_utf8(version).unwrap().starts_with("git version "));
    assert!(git_output(&root.0, &["--version"], 1).is_err());
}

#[test]
fn windows_release_collection_rejects_a_non_pe_artifact_before_sealing_outputs() {
    let root = Temp::new();
    let evidence = root.0.join("evidence");
    fs::create_dir(&evidence).unwrap();
    fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap();
    let source = root.0.join("src-tauri/target/x86_64-pc-windows-gnu/release/aether-tui.exe");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"MZ this is not a PE executable").unwrap();
    assert!(collect_recipe_outputs(&root.0, &evidence, aether_run::windows_release::RECIPE).is_err());
    assert!(!evidence.join("outputs.json").exists());
}

fn minimal_pe_exe() -> Vec<u8> {
    let mut exe = vec![0u8; 1024];
    exe[..2].copy_from_slice(b"MZ");
    exe[60] = 64;
    exe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    exe[70] = 1;
    exe[84] = 240;
    exe[86] = 2;
    exe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    exe[104..108].copy_from_slice(&4096u32.to_le_bytes());
    let section = 88 + 240;
    exe[section + 12..section + 16].copy_from_slice(&4096u32.to_le_bytes());
    exe[section + 16..section + 20].copy_from_slice(&512u32.to_le_bytes());
    exe[section + 20..section + 24].copy_from_slice(&512u32.to_le_bytes());
    exe[section + 39] = 0x20;
    exe
}

#[test]
fn deliver_collection_seals_all_ten_binaries_validates_windows_pe_and_rejects_oversize() {
    let root = Temp::new();
    let evidence = root.0.join("evidence");
    fs::create_dir(&evidence).unwrap();
    fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap();
    let pe = minimal_pe_exe();
    for name in aether_run::deliver::ALL_FILES {
        let dest = root.0.join(release_relative(name, aether_run::deliver::RECIPE));
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        if aether_run::deliver::is_windows_file(name) {
            fs::write(&dest, &pe).unwrap();
        } else {
            fs::write(&dest, format!("\x7fELF-{name}")).unwrap();
        }
    }
    collect_recipe_outputs(&root.0, &evidence, aether_run::deliver::RECIPE).unwrap();
    let stamps: BTreeMap<String, OutputStamp> = serde_json::from_slice(&fs::read(evidence.join("outputs.json")).unwrap()).unwrap();
    assert_eq!(stamps.len(), 10);
    for name in aether_run::deliver::ALL_FILES {
        let stamp = stamps.get(name).unwrap();
        assert!(stamp.sha256.is_some(), "{name}");
        assert!(evidence.join(name).is_file(), "{name}");
    }

    // Any oversized binary fails deliver (never silently skipped with sha256: None).
    let oversized_evidence = root.0.join("evidence-oversize");
    fs::create_dir(&oversized_evidence).unwrap();
    fs::set_permissions(&oversized_evidence, fs::Permissions::from_mode(0o700)).unwrap();
    let linux_bin = root.0.join(release_relative("aether-tui", aether_run::deliver::RECIPE));
    fs::File::create(&linux_bin).unwrap().set_len(MAX_OUTPUT + 1).unwrap();
    assert!(collect_recipe_outputs(&root.0, &oversized_evidence, aether_run::deliver::RECIPE).is_err());
    assert!(!oversized_evidence.join("outputs.json").exists());

    // Invalid Windows PE fails deliver before sealing.
    fs::write(&linux_bin, b"\x7fELF-ok").unwrap();
    let bad_evidence = root.0.join("evidence-bad-pe");
    fs::create_dir(&bad_evidence).unwrap();
    fs::set_permissions(&bad_evidence, fs::Permissions::from_mode(0o700)).unwrap();
    let win_bin = root.0.join(release_relative("aether-worktrees.exe", aether_run::deliver::RECIPE));
    fs::write(&win_bin, b"not-a-pe").unwrap();
    assert!(collect_recipe_outputs(&root.0, &bad_evidence, aether_run::deliver::RECIPE).is_err());
    assert!(!bad_evidence.join("outputs.json").exists());
}

#[test]
fn clean_debug_targets_removes_debug_dirs_keeps_release_and_rejects_symlinks() {
    let root = Temp::new();
    let debug_tauri = root.0.join("src-tauri/target/debug");
    let release_tauri = root.0.join("src-tauri/target/release");
    let debug_node = root.0.join("crates/aether-node/target/debug");
    for dir in [&debug_tauri, &release_tauri, &debug_node] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(debug_tauri.join("artifact"), b"debug").unwrap();
    fs::write(release_tauri.join("keep"), b"release").unwrap();
    fs::write(debug_node.join("artifact"), b"debug").unwrap();
    clean_debug_targets(&root.0).unwrap();
    assert!(!debug_tauri.exists());
    assert!(!debug_node.exists());
    assert_eq!(fs::read(release_tauri.join("keep")).unwrap(), b"release");

    let outside = Temp::new();
    let run_crate = root.0.join("crates/aether-run");
    fs::create_dir_all(&run_crate).unwrap();
    std::os::unix::fs::symlink(&outside.0, run_crate.join("target")).unwrap();
    assert!(clean_debug_targets(&root.0).is_err());
    assert!(outside.0.exists());
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("aether-node-git-limit-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
}

impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
