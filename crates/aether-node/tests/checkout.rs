use aether_node::checkout::{copy_regular_tree, offline_cache, validate_source_path, collect_release_outputs, validate_toolchain, MAX_CHECKOUT_ENTRIES, RELEASE_OUTPUTS};
use std::{collections::BTreeMap, fs, os::unix::fs::symlink, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn root() -> PathBuf {
    let path = std::env::temp_dir().join(format!("aether-node-checkout-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap(); }
    path
}

#[test]
fn bare_object_tree_copy_is_independent_and_preserves_bytes() {
    let root = root();
    let source = root.join("source");
    let target = root.join("target");
    fs::create_dir_all(source.join("objects/pack")).unwrap();
    fs::write(source.join("objects/pack/pack-data"), b"packed fixture").unwrap();
    fs::write(source.join("objects/loose"), b"loose fixture").unwrap();
    copy_regular_tree(&source.join("objects"), &target, MAX_CHECKOUT_ENTRIES).unwrap();
    assert_eq!(fs::read(target.join("pack/pack-data")).unwrap(), b"packed fixture");
    assert_eq!(fs::read(target.join("loose")).unwrap(), b"loose fixture");
    fs::write(source.join("objects/pack/pack-data"), b"changed").unwrap();
    assert_eq!(fs::read(target.join("pack/pack-data")).unwrap(), b"packed fixture");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn source_symlink_is_rejected_without_following_it() {
    let root = root();
    let real = root.join("real");
    fs::create_dir(&real).unwrap();
    let alias = root.join("alias");
    symlink(&real, &alias).unwrap();
    assert!(validate_source_path(&alias).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn source_tree_symlink_and_entry_overflow_fail_closed() {
    let root = root();
    let source = root.join("source");
    let target = root.join("target");
    fs::create_dir(&source).unwrap();
    let outside = root.join("outside");
    fs::write(&outside, b"not copied").unwrap();
    symlink(&outside, source.join("leak")).unwrap();
    assert!(copy_regular_tree(&source, &target, 8).is_err());
    assert!(!target.join("leak").exists());
    let bounded_source = root.join("bounded-source");
    fs::create_dir(&bounded_source).unwrap();
    fs::write(bounded_source.join("one"), b"1").unwrap();
    fs::write(bounded_source.join("two"), b"2").unwrap();
    assert!(copy_regular_tree(&bounded_source, &root.join("bounded-target"), 1).is_err());
    let deep = root.join("deep");
    fs::create_dir_all(deep.join("d/".repeat(130))).unwrap();
    assert!(copy_regular_tree(&deep, &root.join("deep-copy"), MAX_CHECKOUT_ENTRIES).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn offline_cache_requires_three_preprovisioned_read_only_trees_and_rejects_credentials() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let root = root();
    let project = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    for path in [root.join(project).join("cargo/registry"), root.join(project).join("cargo/git"), root.join(project).join("npm")] {
        fs::DirBuilder::new().recursive(true).mode(0o755).create(&path).unwrap();
    }
    fs::write(root.join(project).join("toolchain.json"), br#"{"git":"git version 2.45.0","node":"v22.1.0","npm":"10.1.0","cargo":"cargo 1.80.0","rustc":"rustc 1.80.0"}"#).unwrap();
    fs::set_permissions(root.join(project).join("toolchain.json"), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(offline_cache(&root, project).is_ok());
    let observed: BTreeMap<String, String> = [("git", "git version 2.45.0"), ("node", "v22.1.0"), ("npm", "10.1.0"), ("cargo", "cargo 1.80.0"), ("rustc", "rustc 1.80.0")]
        .into_iter().map(|(name, version)| (name.to_owned(), version.to_owned())).collect();
    assert!(validate_toolchain(&root, project, &observed).is_ok());
    let changed = [("git", "git version 2.45.0"), ("node", "v23.0.0"), ("npm", "10.1.0"), ("cargo", "cargo 1.80.0"), ("rustc", "rustc 1.80.0")]
        .into_iter().map(|(name, version)| (name.to_owned(), version.to_owned())).collect();
    assert!(validate_toolchain(&root, project, &changed).is_err());
    fs::write(root.join(project).join("npm/.npmrc"), b"not a credential").unwrap();
    assert!(offline_cache(&root, project).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn offline_cache_accepts_a_credentials_module_only_inside_an_unpacked_crate() {
    let root = root();
    let project = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let base = root.join(project);
    let registry = base.join("cargo/registry");
    // windows-sys, a dependency of this repository, ships this source module.
    let module = registry.join("src/index.crates.io-0/windows-sys-0.61.2/src/Windows/Win32/Security/Credentials");
    for path in [&module, &base.join("cargo/git"), &base.join("npm")] { fs::create_dir_all(path).unwrap(); }
    fs::write(module.join("mod.rs"), b"// bindings").unwrap();
    assert!(offline_cache(&root, project).is_ok());

    // What the module holds is still checked, and so is a file with that name.
    for file in [module.join("token.json"), registry.join("src/index.crates.io-0/windows-sys-0.61.2/credentials")] {
        fs::write(&file, b"{}").unwrap();
        assert!(offline_cache(&root, project).is_err(), "{}", file.display());
        fs::remove_file(&file).unwrap();
    }
    // Outside an unpacked crate the name keeps being refused.
    for folder in [registry.join("credentials"), registry.join("src/credentials"), registry.join("src/index.crates.io-0/credentials"),
        base.join("cargo/git/credentials"), base.join("npm/src/a/b/credentials")] {
        fs::create_dir_all(&folder).unwrap();
        assert!(offline_cache(&root, project).is_err(), "{}", folder.display());
        fs::remove_dir(&folder).unwrap();
    }
    assert!(offline_cache(&root, project).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn offline_cache_only_accepts_the_winnow_token_source_module() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let root = root();
    let project = "a".repeat(64);
    let base = root.join(&project);
    let index = base.join("cargo/registry/src/index.crates.io-1949cf8c6b5b557f");
    let module = index.join("winnow-1.0.5/src/token");
    for path in [&module, &base.join("cargo/git"), &base.join("npm")] { fs::create_dir_all(path).unwrap(); }
    let check = || offline_cache(&root, &project);
    let blocked = || assert_eq!(check().unwrap_err(), "offline cache contains credential-named data");
    blocked();
    fs::write(module.join("mod.rs"), b"// module").unwrap();
    check().unwrap();
    for bad in [index.join("unrelated-1.0.5/src/token"), index.join("winnow-1.0.5/other/token"),
        base.join("npm/winnow-1.0.5/src/token")] {
        fs::create_dir_all(&bad).unwrap();
        fs::write(bad.join("mod.rs"), b"// module").unwrap();
        blocked();
        fs::remove_dir_all(bad).unwrap();
    }
    fs::write(module.join("token.json"), b"{}").unwrap();
    blocked();
    fs::remove_file(module.join("token.json")).unwrap();
    fs::set_permissions(&module, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(check().is_err());
    fs::remove_dir_all(&module).unwrap();
    fs::write(&module, b"not a module").unwrap();
    blocked();
    fs::remove_file(&module).unwrap();
    symlink(&base, &module).unwrap();
    blocked();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn release_output_copy_is_fixed_allowlist_only_and_independent() {
    let root = root();
    let checkout = root.join("checkout");
    let evidence = root.join("evidence");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&evidence).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap(); }
    fs::create_dir_all(checkout.join("src-tauri/target/release")).unwrap();
    fs::create_dir_all(checkout.join("crates/aether-worktrees/target/release")).unwrap();
    for name in RELEASE_OUTPUTS {
        let parent = if name == "aether-worktrees" { "crates/aether-worktrees/target/release" } else { "src-tauri/target/release" };
        fs::write(checkout.join(parent).join(name), format!("ELF fixture {name}")).unwrap();
    }
    collect_release_outputs(&checkout, &evidence).unwrap();
    for name in RELEASE_OUTPUTS { assert_eq!(fs::read(evidence.join(name)).unwrap(), fs::read(if name == "aether-worktrees" { checkout.join("crates/aether-worktrees/target/release").join(name) } else { checkout.join("src-tauri/target/release").join(name) }).unwrap()); }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn release_collection_accepts_cargo_hardlinks_and_keeps_oversize_outputs_unmaterialized() {
    let root = root();
    let checkout = root.join("checkout");
    let evidence = root.join("evidence");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&evidence).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap(); }
    let release = checkout.join("src-tauri/target/release");
    let deps = release.join("deps");
    fs::create_dir_all(&deps).unwrap();
    fs::create_dir_all(checkout.join("crates/aether-worktrees/target/release")).unwrap();
    let hardlinked = release.join("aether-tui");
    fs::write(&hardlinked, b"linked cargo artifact").unwrap();
    fs::hard_link(&hardlinked, deps.join("aether_tui-hash")).unwrap();
    for name in RELEASE_OUTPUTS.iter().skip(1).take(3) { fs::write(release.join(name), b"small output").unwrap(); }
    let oversized = checkout.join("crates/aether-worktrees/target/release/aether-worktrees");
    fs::File::create(&oversized).unwrap().set_len(128 * 1024 * 1024 + 1).unwrap();

    let linked_root = root.join("linked-checkout");
    symlink(&checkout, &linked_root).unwrap();
    assert!(collect_release_outputs(&linked_root, &evidence).is_err());
    assert_eq!(fs::read_dir(&evidence).unwrap().count(), 0);
    collect_release_outputs(&checkout, &evidence).unwrap();
    assert_eq!(fs::read(evidence.join("aether-tui")).unwrap(), b"linked cargo artifact");
    assert!(!evidence.join("aether-worktrees").exists());
    let stamps: serde_json::Value = serde_json::from_slice(&fs::read(evidence.join("outputs.json")).unwrap()).unwrap();
    assert_eq!(stamps["aether-worktrees"]["bytes"], 128 * 1024 * 1024 + 1);
    assert!(stamps["aether-worktrees"]["sha256"].is_null());
    assert_eq!(stamps["aether-tui"]["sha256"], aether_run::sha256(b"linked cargo artifact"));
    fs::write(deps.join("aether_tui-hash"), b"modified later").unwrap();
    assert_eq!(fs::read(evidence.join("aether-tui")).unwrap(), b"linked cargo artifact");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn release_collection_rejects_special_file_outputs_without_reading_them() {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let root = root();
    let checkout = root.join("checkout");
    let evidence = root.join("evidence");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&evidence).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap(); }
    let release = checkout.join("src-tauri/target/release");
    fs::create_dir_all(&release).unwrap();
    fs::create_dir_all(checkout.join("crates/aether-worktrees/target/release")).unwrap();
    fs::write(release.join("aether-tui"), b"fixture").unwrap();
    let fifo = release.join("aether-observer");
    let path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    assert!(collect_release_outputs(&checkout, &evidence).is_err());
    assert!(!evidence.join("aether-observer").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn missing_or_symlink_release_output_fails_closed() {
    let root = root();
    let checkout = root.join("checkout");
    let evidence = root.join("evidence");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&evidence).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).unwrap(); }
    fs::create_dir_all(checkout.join("src-tauri/target/release")).unwrap();
    fs::create_dir_all(checkout.join("crates/aether-worktrees/target/release")).unwrap();
    for name in RELEASE_OUTPUTS.iter().take(4) { fs::write(checkout.join("src-tauri/target/release").join(name), b"fixture").unwrap(); }
    let outside = root.join("outside");
    fs::write(&outside, b"must not be copied").unwrap();
    symlink(&outside, checkout.join("crates/aether-worktrees/target/release/aether-worktrees")).unwrap();
    assert!(collect_release_outputs(&checkout, &evidence).is_err());
    assert!(!evidence.join("aether-worktrees").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn materializes_a_real_regular_git_tree_with_detached_head_and_no_inherited_refs() {
    use aether_node::checkout::materialize;
    use std::{os::unix::fs::PermissionsExt, process::Command};
    let root = root();
    let repo = root.join("source");
    let checkout = root.join("checkout");
    for dir in [&repo,&checkout] {
        fs::create_dir(dir).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let git = |args: &[&str]| {
        let out = Command::new("/usr/bin/git").current_dir(&repo).env_clear()
            .env("HOME",&root).env("PATH","/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM","1")
            .args(["-c","core.hooksPath=/dev/null","-c","user.name=Fixture","-c","user.email=fixture@example.invalid"])
            .args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}",String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git(&["init","-q"]);
    fs::write(repo.join("parent.txt"),b"approved ancestor").unwrap();
    git(&["add","--","parent.txt"]);
    git(&["commit","-qm","parent"]);
    let parent = git(&["rev-parse","HEAD"]);
    fs::write(repo.join("some name.txt"),b"approved").unwrap();
    git(&["add","--","some name.txt"]);
    git(&["commit","-qm","fixture"]);
    let commit = git(&["rev-parse","HEAD"]);
    fs::write(repo.join("later.txt"),b"not part of the approved history").unwrap();
    git(&["add","--","later.txt"]);
    git(&["commit","-qm","later"]);
    let other = git(&["rev-parse","HEAD"]);
    let blob = git(&["rev-parse","HEAD:later.txt"]);
    // Git follows the login umask, which is group-writable on Debian 13.
    fs::set_permissions(repo.join(".git"), fs::Permissions::from_mode(0o700)).unwrap();
    materialize(&repo.join(".git"), &commit, &checkout).unwrap();
    let objects = git(&["-C", checkout.to_str().unwrap(), "cat-file",
        "--batch-all-objects", "--batch-check=%(objectname)"]);
    assert!(objects.lines().any(|id| id == parent.as_str()));
    assert!(objects.lines().any(|id| id == commit.as_str()));
    assert!(!objects.lines().any(|id| id == other.as_str() || id == blob.as_str()));
    assert_eq!(git(&["rev-parse","HEAD"]), other);
    assert!(!checkout.join(".git/objects/.source").exists());
    assert_eq!(fs::read(checkout.join("some name.txt")).unwrap(),b"approved");
    assert_eq!(fs::read_to_string(checkout.join(".git/HEAD")).unwrap().trim(),commit);
    assert!(!checkout.join(".git/objects/info/alternates").exists());
    assert!(!checkout.join(".git/hooks").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn large_required_output_stays_on_the_node_without_becoming_a_missing_release() {
    use std::os::unix::fs::PermissionsExt;
    let root = root();
    let checkout = root.join("checkout");
    let evidence = root.join("evidence");
    fs::create_dir(&evidence).unwrap();
    fs::set_permissions(&evidence,fs::Permissions::from_mode(0o700)).unwrap();
    for name in RELEASE_OUTPUTS {
        let folder = if name == "aether-worktrees" { "crates/aether-worktrees" } else { "src-tauri" };
        let dir = checkout.join(folder).join("target/release");
        fs::create_dir_all(&dir).unwrap();
        let file = fs::File::create(dir.join(name)).unwrap();
        file.set_len(if name == "aether-tui" { 129 * 1024 * 1024 } else { 1 }).unwrap();
    }
    collect_release_outputs(&checkout,&evidence).unwrap();
    assert!(!evidence.join("aether-tui").exists());
    let stamps: serde_json::Value = serde_json::from_slice(&fs::read(evidence.join("outputs.json")).unwrap()).unwrap();
    assert_eq!(stamps["aether-tui"]["bytes"],129 * 1024 * 1024);
    assert_eq!(stamps["aether-tui"]["sha256"],serde_json::Value::Null);
    fs::remove_dir_all(root).unwrap();
}
