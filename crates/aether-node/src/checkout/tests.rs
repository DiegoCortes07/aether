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
