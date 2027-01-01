use super::*;

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("observer-exe-copy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn fake_exe(dir: &Dir, bytes: &[u8]) -> PathBuf {
    let p = dir.0.join("agent-radar.exe");
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn name_is_stable_per_build_and_changes_with_it() {
    let a = copy_name(10, 20);
    assert_eq!(a, copy_name(10, 20));
    assert_ne!(a, copy_name(11, 20));
    assert_ne!(a, copy_name(10, 21));
    let ext = crate::platform_paths::exe("");
    assert!(is_copy_name(&a) && a.starts_with("agent-radar-observer-") && a.ends_with(&ext));
    assert_eq!(a.len(), "agent-radar-observer-".len() + 12 + ext.len());
}

#[test]
fn only_observer_names_match() {
    let ext = crate::platform_paths::exe("");
    assert!(!is_copy_name(&format!("agent-radar-host-0123456789ab{ext}")));
    assert!(!is_copy_name(&format!("agent-radar-observer-0123456789ab{ext}.1.tmp")));
    assert!(!is_copy_name(&format!("agent-radar{ext}")));
}

#[cfg(unix)]
#[test]
fn on_unix_the_copy_has_no_exe_suffix_and_a_temp_file_is_not_a_copy() {
    let name = copy_name(10, 20);
    assert!(!name.contains('.'), "{name}");
    assert!(is_copy_name(&name));
    assert!(!is_copy_name(&format!("{name}.4242.0.tmp")), "a racing copy's temp file must survive the stale sweep");
    assert!(!is_copy_name("agent-radar-observer-"));
    assert!(!is_copy_name("agent-radar-observer-0123456789a"));
    assert!(!is_copy_name("agent-radar-observer-0123456789abc"));
    assert!(!is_copy_name("agent-radar-observer-0123456789zz"));
}

#[cfg(unix)]
#[test]
fn on_unix_the_copy_is_executable_0755() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new();
    let root = dir.0.join("root");
    let source = fake_exe(&dir, b"build");
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o700)).unwrap();
    let copy = ensure_copy(&source, &root).unwrap();
    assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o755);
    assert!(!copy.to_string_lossy().ends_with(".exe"));
}

#[test]
fn copy_is_made_once_inside_bin_and_not_recopied() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let exe = fake_exe(&dir, b"build one");
    let first = ensure_copy(&exe, &root).unwrap();
    assert_eq!(first.parent().unwrap(), root.join("bin"));
    assert_eq!(std::fs::read(&first).unwrap(), b"build one");
    // A same-length sentinel proves the second call leaves a complete copy alone.
    std::fs::write(&first, b"sentinel!").unwrap();
    assert_eq!(ensure_copy(&exe, &root).unwrap(), first);
    assert_eq!(std::fs::read(&first).unwrap(), b"sentinel!");
    let leftovers: Vec<_> = std::fs::read_dir(root.join("bin")).unwrap().flatten().collect();
    assert_eq!(leftovers.len(), 1);
}

#[test]
fn stale_observer_copies_go_and_other_files_stay() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ext = crate::platform_paths::exe("");
    let stale = bin.join(format!("agent-radar-observer-000000000000{ext}"));
    let host = bin.join(format!("agent-radar-host-000000000000{ext}"));
    let other = bin.join("notes.txt");
    for p in [&stale, &host, &other] { std::fs::write(p, b"x").unwrap(); }
    let copy = ensure_copy(&fake_exe(&dir, b"build"), &root).unwrap();
    assert!(copy.is_file() && !stale.exists() && host.is_file() && other.is_file());
}

/// The process that carries the orders has a copy of its own: the one of the observer may be running, and the other way round.
#[test]
fn each_use_keeps_its_own_copy_and_sweeps_only_that_one() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let old = fake_exe(&dir, b"old build");
    let (observer, orders) = (ensure_copy(&old, &root).unwrap(), ensure_orders_copy(&old, &root).unwrap());
    assert_ne!(observer, orders);
    let name = orders.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("agent-radar-orders-") && !is_copy_name(&name), "{name}");
    let new = fake_exe(&dir, b"a newer build");
    let newer = ensure_orders_copy(&new, &root).unwrap();
    assert!(newer.is_file() && !orders.exists() && observer.is_file());
    ensure_copy(&new, &root).unwrap();
    assert!(newer.is_file() && !observer.exists());
}

#[cfg(windows)]
#[test]
fn a_locked_stale_copy_is_skipped_without_error() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = Dir::new();
    let root = dir.0.join("root");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let stale = bin.join("agent-radar-observer-000000000000.exe");
    std::fs::write(&stale, b"running").unwrap();
    // Share read/write but not delete, like an image mapped by a running process.
    let _held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&stale).unwrap();
    let copy = ensure_copy(&fake_exe(&dir, b"build"), &root).unwrap();
    assert!(copy.is_file() && stale.is_file());
}

#[test]
fn a_missing_exe_is_an_error() {
    let dir = Dir::new();
    assert!(ensure_copy(&dir.0.join("nope.exe"), &dir.0.join("root")).is_err());
}

// The tests below until the end of the file were designed by the independent verifier of T6c5a.
fn exe_name(exe: &Path) -> String {
    let m = std::fs::metadata(exe).unwrap();
    copy_name(m.len(), m.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_nanos())
}

#[test]
fn a_directory_named_like_the_current_copy_is_an_error_and_leaves_no_tmp() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let exe = fake_exe(&dir, b"b");
    let target = root.join("bin").join(exe_name(&exe));
    std::fs::create_dir_all(&target).unwrap();
    assert!(ensure_copy(&exe, &root).is_err());
    assert!(target.is_dir());
    assert_eq!(std::fs::read_dir(root.join("bin")).unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn stale_named_directory_and_junction_are_never_followed() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let bin = root.join("bin");
    let outside = dir.0.join("outside");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let real_dir = bin.join("agent-radar-observer-bbbbbbbbbbbb.exe");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::write(real_dir.join("inner"), b"x").unwrap();
    let junction = bin.join("agent-radar-observer-cccccccccccc.exe");
    let st = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&junction).arg(&outside)
        .stdout(std::process::Stdio::null()).status().unwrap();
    assert!(st.success());
    ensure_copy(&fake_exe(&dir, b"b"), &root).unwrap();
    assert!(outside.join("keep.txt").is_file() && real_dir.join("inner").is_file());
}

#[test]
fn an_unusable_data_root_is_an_error() {
    let dir = Dir::new();
    let exe = fake_exe(&dir, b"b");
    let file_root = dir.0.join("fileroot");
    std::fs::write(&file_root, b"x").unwrap();
    assert!(ensure_copy(&exe, &file_root).is_err());
    let root = dir.0.join("root2");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("bin"), b"x").unwrap();
    assert!(ensure_copy(&exe, &root).is_err());
}

#[test]
fn concurrent_callers_converge_on_one_complete_copy() {
    let dir = Dir::new();
    let root = std::sync::Arc::new(dir.0.join("root"));
    let payload = vec![7u8; 8 * 1024 * 1024];
    let exe = std::sync::Arc::new(fake_exe(&dir, &payload));
    let hs: Vec<_> = (0..8).map(|_| { let (r, e) = (root.clone(), exe.clone()); std::thread::spawn(move || ensure_copy(&e, &r)) }).collect();
    assert!(hs.into_iter().all(|h| h.join().unwrap().is_ok()));
    assert_eq!(std::fs::read(root.join("bin").join(exe_name(&exe))).unwrap(), payload);
    assert_eq!(std::fs::read_dir(root.join("bin")).unwrap().count(), 1);
}

#[test]
fn a_truncated_existing_copy_is_replaced_by_the_full_build() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let exe = fake_exe(&dir, b"the full build");
    let target = root.join("bin").join(exe_name(&exe));
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"trunc").unwrap();
    assert_eq!(ensure_copy(&exe, &root).unwrap(), target);
    assert_eq!(std::fs::read(&target).unwrap(), b"the full build");
    assert_eq!(std::fs::read_dir(root.join("bin")).unwrap().count(), 1);
}

#[test]
fn a_failed_copy_leaves_no_tmp_behind() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    // A directory as the source passes the metadata step and fails inside the copy.
    let exe = dir.0.join("exe-is-a-dir");
    std::fs::create_dir_all(&exe).unwrap();
    assert!(ensure_copy(&exe, &root).is_err());
    assert_eq!(std::fs::read_dir(root.join("bin")).unwrap().count(), 0);
}

#[test]
fn tmp_names_are_unique_per_call() {
    let bin = Path::new("bin");
    assert_ne!(tmp_path(bin, "n"), tmp_path(bin, "n"));
}

/// Helper for the running-image test: sleeps (bounded) only when its working directory holds `probe-sleep`.
#[test]
fn probe_sleeper() {
    if Path::new("probe-sleep").is_file() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}

struct Kill(std::process::Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Runs a copy of this test binary from the stale name, filtered to `probe_sleeper` (which sleeps because the
// child's working directory holds the marker), so the OS really holds that image; cleanup must leave it alone.
#[cfg(windows)]
#[test]
fn a_running_stale_copy_survives() {
    let dir = Dir::new();
    let root = dir.0.join("root");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let work = dir.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("probe-sleep"), b"1").unwrap();
    let stale = bin.join("agent-radar-observer-aaaaaaaaaaaa.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &stale).unwrap();
    let child = std::process::Command::new(&stale)
        .args(["--exact", "observer::exe_copy::tests::probe_sleeper", "--test-threads=1"])
        .current_dir(&work)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .spawn().unwrap();
    let _guard = Kill(child);
    // The image is locked once the process runs: a write open is denied. Bounded wait.
    let started = std::time::Instant::now();
    while std::fs::OpenOptions::new().write(true).open(&stale).is_ok() {
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "child never held its image");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let copy = ensure_copy(&fake_exe(&dir, b"build"), &root).unwrap();
    assert!(copy.is_file() && stale.is_file());
}
