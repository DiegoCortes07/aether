use super::git::*;
use super::snapshot::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn no_stop() -> AtomicBool { AtomicBool::new(false) }

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-snap-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A repository with one commit holding `base` files.
fn repo(tag: &str, base: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(tag);
    git_in(&dir, &["init", "-q"]);
    for (rel, text) in base { write(&dir, rel, text); }
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "c"]);
    dir
}

/// Where the copy goes: next to the repository, never inside it.
fn dest_for(tag: &str) -> PathBuf { scratch(tag).join("copy") }

fn files_under(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let p = entry.path();
            if entry.file_type().unwrap().is_dir() { walk(base, &p, out); }
            else { out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/")); }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Every byte of every file under the folder (tree and .git), by path, plus the size and time of the index.
fn fingerprint(root: &Path) -> Vec<(String, u64)> {
    use std::hash::{Hash, Hasher};
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let p = entry.path();
            if entry.file_type().unwrap().is_dir() { walk(base, &p, out); continue; }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::fs::read(&p).unwrap().hash(&mut h);
            out.push((p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), h.finish()));
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    let index = std::fs::metadata(root.join(".git").join("index")).unwrap();
    out.push(("index-len".into(), index.len()));
    out.push(("index-mtime".into(), index.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64));
    out.sort();
    out
}

fn ready(outcome: Outcome) -> Snapshot {
    match outcome {
        Outcome::Ready(s) => s,
        other => panic!("expected a complete snapshot, got {other:?}"),
    }
}

// ---- it only reads --------------------------------------------------------------------------------------------

#[test]
fn taking_a_snapshot_changes_nothing_of_the_tree_the_index_the_stash_or_the_status() {
    let dir = repo("readonly", &[("a.txt", "one\n"), ("m.txt", "m\n"), ("d.txt", "d\n"), ("z.txt", "z\n"), (".gitignore", "i.log\n")]);
    write(&dir, "z.txt", "z stashed\n");
    git_in(&dir, &["stash", "push", "-q"]);
    write(&dir, "m.txt", "m modified\n");
    write(&dir, "s.txt", "staged new\n");
    git_in(&dir, &["add", "s.txt"]);
    write(&dir, "n.txt", "untracked\n");
    write(&dir, "i.log", "ignored\n");
    std::fs::remove_file(dir.join("d.txt")).unwrap();
    // make the index stat-dirty on purpose: a plain `git status` would rewrite it
    write(&dir, "a.txt", "ONE\n");
    let before = fingerprint(&dir);
    let status_before = git_in(&dir, &["--no-optional-locks", "status", "--porcelain=v2"]);
    let stash_before = git_in(&dir, &["rev-parse", "refs/stash"]);
    let dest = dest_for("readonly-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert!(snapshot.files >= 5);
    assert_eq!(fingerprint(&dir), before, "the tree, .git/index and every ref are byte for byte the same");
    assert_eq!(git_in(&dir, &["--no-optional-locks", "status", "--porcelain=v2"]), status_before);
    assert_eq!(git_in(&dir, &["rev-parse", "refs/stash"]), stash_before);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

// ---- what is copied ---------------------------------------------------------------------------------------------

#[test]
fn the_copy_has_the_tree_as_it_is_now_new_files_included_ignored_and_deleted_ones_left_out() {
    let dir = repo("content", &[("a.txt", "one\n"), ("m.txt", "m\n"), ("d.txt", "d\n"), (".gitignore", "i.log\ntarget/\n")]);
    write(&dir, "m.txt", "m modified now\n");
    write(&dir, "n.txt", "untracked\n");
    write(&dir, "sub dir/ñandú nuevo.txt", "hola\n");
    write(&dir, "i.log", "ignored\n");
    write(&dir, "target/out.bin", "ignored too\n");
    std::fs::remove_file(dir.join("d.txt")).unwrap();
    let dest = dest_for("content-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert_eq!(files_under(&dest), vec![".gitignore", "a.txt", "m.txt", "n.txt", "sub dir/ñandú nuevo.txt"]);
    assert_eq!(std::fs::read_to_string(dest.join("m.txt")).unwrap(), "m modified now\n", "the working copy, not HEAD");
    assert_eq!(std::fs::read_to_string(dest.join("sub dir").join("ñandú nuevo.txt")).unwrap(), "hola\n");
    assert!(!dest.join(".git").exists());
    assert_eq!((snapshot.files, snapshot.deleted), (5, 1));
    assert_eq!(snapshot.bytes, 14 + 4 + 15 + 10 + 5, ".gitignore, a, m, n and the file in the folder with spaces");
    assert_eq!(snapshot.root, dest);
    assert_eq!(snapshot.project_rel, "");
    assert!(snapshot.errors.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_project_that_is_a_subfolder_copies_the_whole_work_tree_and_says_where_it_sits() {
    let dir = repo("mono", &[("root.txt", "r\n"), ("packages/app/a.txt", "a\n"), ("packages/lib/l.txt", "l\n")]);
    write(&dir, "packages/app/new.txt", "n\n");
    let dest = dest_for("mono-dest");
    let snapshot = ready(take(&SystemGit, &dir.join("packages").join("app"), &dest, &no_stop()));
    assert_eq!(files_under(&dest), vec!["packages/app/a.txt", "packages/app/new.txt", "packages/lib/l.txt", "root.txt"]);
    assert_eq!(snapshot.project_rel, "packages/app/");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_file_list_of_more_than_64_kib_and_a_path_of_more_than_260_characters_work() {
    let dir = repo("big", &[("seed.txt", "s\n")]);
    for i in 0..1500 {
        write(&dir, &format!("many/file_with_a_rather_long_name_to_fill_the_list_{i:05}.txt"), "x");
    }
    let mut deep = PathBuf::new();
    for _ in 0..12 { deep.push("directory_with_a_long_name"); }
    let rel_deep = format!("{}/leaf.txt", deep.to_string_lossy().replace('\\', "/"));
    assert!(rel_deep.len() > 260, "{}", rel_deep.len());
    let long = |p: PathBuf| if cfg!(windows) { PathBuf::from(format!(r"\\?\{}", p.display())) } else { p };
    let deep_dir = long(dir.join(&deep));
    std::fs::create_dir_all(&deep_dir).unwrap();
    std::fs::write(deep_dir.join("leaf.txt"), "deep").unwrap();
    let list = SystemGit.list_files(&dir, &no_stop()).unwrap();
    assert!(list.bytes.len() > 64 * 1024, "{} bytes", list.bytes.len());
    let dest = dest_for("big-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert_eq!(snapshot.files, 1 + 1500 + 1);
    assert_eq!(std::fs::read_to_string(long(dest.join(&deep)).join("leaf.txt")).unwrap(), "deep");
    let _ = std::fs::remove_dir_all(long(dir.clone()));
    let _ = std::fs::remove_dir_all(long(dest.parent().unwrap().to_path_buf()));
}

// ---- what is never followed ---------------------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn a_junction_is_not_followed_and_is_noted_and_nothing_behind_it_is_copied() {
    let outside = scratch("outside");
    std::fs::write(outside.join("secret.txt"), "do not copy").unwrap();
    let dir = repo("junction", &[("a.txt", "a\n")]);
    let link = dir.join("linkdir");
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &link.to_string_lossy(), &outside.to_string_lossy()]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
    let dest = dest_for("junction-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert_eq!(files_under(&dest), vec!["a.txt"], "nothing from behind the junction");
    assert!(snapshot.notes.iter().any(|n| n.contains("linkdir")), "{:?}", snapshot.notes);
    assert!(outside.join("secret.txt").exists(), "and the target was not touched");
    let _ = std::process::Command::new("cmd").args(["/c", "rmdir", &link.to_string_lossy()]).output();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_nested_repository_is_left_out_and_noted() {
    let dir = repo("nested", &[("a.txt", "a\n")]);
    let inner = dir.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    git_in(&inner, &["init", "-q"]);
    write(&inner, "x.txt", "x");
    let dest = dest_for("nested-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert_eq!(files_under(&dest), vec!["a.txt"]);
    assert!(snapshot.notes.iter().any(|n| n.contains("inner")), "{:?}", snapshot.notes);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

// ---- limits ------------------------------------------------------------------------------------------------------

#[test]
fn too_many_files_or_too_many_bytes_is_unavailable_and_leaves_nothing_behind() {
    let dir = repo("caps", &[("a.txt", "aaaaaaaaaa"), ("b.txt", "bbbbbbbbbb"), ("c.txt", "cccccccccc")]);
    let dest = dest_for("caps-dest");
    let by_files = take_with(&SystemGit, &dir, &dest, Limits { max_files: 2, max_bytes: u64::MAX }, &no_stop(), &|_, _| {});
    assert!(matches!(&by_files, Outcome::Unavailable(why) if why.contains("demasiado grande")), "{by_files:?}");
    assert!(!dest.exists(), "a refused snapshot leaves no folder");
    let by_bytes = take_with(&SystemGit, &dir, &dest, Limits { max_files: 100, max_bytes: 29 }, &no_stop(), &|_, _| {});
    assert!(matches!(&by_bytes, Outcome::Unavailable(why) if why.contains("demasiado grande")), "{by_bytes:?}");
    assert!(!dest.exists());
    let exact = take_with(&SystemGit, &dir, &dest, Limits { max_files: 3, max_bytes: 30 }, &no_stop(), &|_, _| {});
    assert!(matches!(exact, Outcome::Ready(_)), "exactly the limits is fine: {exact:?}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

// ---- files that change or cannot be read ------------------------------------------------------------------------

#[test]
fn a_file_that_changes_while_it_is_copied_is_tried_once_more_and_then_called_unstable() {
    let dir = repo("unstable", &[("a.txt", "a\n"), ("m.txt", "m\n")]);
    let dest = dest_for("unstable-dest");
    let append = |p: &Path| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
        f.write_all(b"more ").unwrap();
    };
    // changes on every attempt: unstable, and nothing is left
    let always = take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, _| { if p.ends_with("m.txt") { append(p); } });
    assert_eq!(always, Outcome::Unstable);
    assert!(!dest.exists());
    // changes on the first attempt only: the retry is stable and the copy has the final content
    let once = ready(take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, attempt| { if attempt == 0 && p.ends_with("m.txt") { append(p); } }));
    assert!(once.errors.is_empty());
    assert!(std::fs::read_to_string(dest.join("m.txt")).unwrap().ends_with("more more "), "{:?}", std::fs::read_to_string(dest.join("m.txt")));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_makes_the_snapshot_partial_and_names_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = repo("locked", &[("a.txt", "a\n"), ("locked.txt", "l\n")]);
    let _held = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(dir.join("locked.txt")).unwrap();
    let dest = dest_for("locked-dest");
    let outcome = take(&SystemGit, &dir, &dest, &no_stop());
    let Outcome::Partial(snapshot) = outcome else { panic!("expected partial, got {outcome:?}") };
    assert_eq!(snapshot.errors.len(), 1, "{:?}", snapshot.errors);
    assert!(snapshot.errors[0].contains("locked.txt"));
    assert!(dest.join("a.txt").exists(), "the rest was copied");
    drop(_held);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

// ---- where it may write -------------------------------------------------------------------------------------------

#[test]
fn it_refuses_to_write_inside_the_project_around_it_or_over_something_that_is_there() {
    let dir = repo("where", &[("a.txt", "a\n")]);
    let inside = dir.join("copy");
    let o = take(&SystemGit, &dir, &inside, &no_stop());
    assert!(matches!(&o, Outcome::Unavailable(_)), "{o:?}");
    assert!(!inside.exists());
    let around = dir.parent().unwrap().to_path_buf();
    assert!(matches!(take(&SystemGit, &dir, &around, &no_stop()), Outcome::Unavailable(_)), "a destination that contains the project");
    let taken = scratch("where-taken");
    std::fs::write(taken.join("old.txt"), "x").unwrap();
    assert!(matches!(take(&SystemGit, &dir, &taken, &no_stop()), Outcome::Unavailable(_)), "a folder that already has things");
    assert!(taken.join("old.txt").exists());
    let empty = scratch("where-empty");
    assert!(matches!(take(&SystemGit, &dir, &empty, &no_stop()), Outcome::Ready(_)), "an existing empty folder is fine");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&taken);
    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn a_stop_request_or_a_folder_that_is_not_a_repository_gives_nothing() {
    let dir = repo("stop", &[("a.txt", "a\n")]);
    let dest = dest_for("stop-dest");
    let stopped = AtomicBool::new(true);
    assert!(matches!(take(&SystemGit, &dir, &dest, &stopped), Outcome::Unavailable(_)));
    assert!(!dest.exists());
    let plain = scratch("plain");
    write(&plain, "a.txt", "a");
    assert!(matches!(take(&SystemGit, &plain, &dest, &no_stop()), Outcome::Unavailable(_)));
    assert!(!dest.exists());
    assert!(matches!(take(&SystemGit, &plain.join("missing"), &dest, &no_stop()), Outcome::Unavailable(_)));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn discarding_deletes_the_copy_and_only_the_copy() {
    let dir = repo("discard", &[("a.txt", "a\n")]);
    let dest = dest_for("discard-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    assert!(dest.join("a.txt").exists());
    snapshot.discard();
    assert!(!dest.exists());
    assert!(dir.join("a.txt").exists(), "the tree is untouched");
    assert!(dest.parent().unwrap().exists());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

/// What a process that is exiting does to its working folder: an open handle that does not let it be deleted.
#[cfg(windows)]
fn hold_folder(dir: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE: u32 = 0x3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ_WRITE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir).unwrap()
}

#[cfg(windows)]
#[test]
fn discarding_waits_for_a_process_that_is_still_letting_go_of_the_copy() {
    // A killed check can hold its working folder for a moment after the job is terminated: the copy must still go.
    let dir = repo("discard-held", &[("a.txt", "a\n")]);
    let dest = dest_for("discard-held-dest");
    let snapshot = ready(take(&SystemGit, &dir, &dest, &no_stop()));
    let held = hold_folder(&dest);
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(held);
    });
    snapshot.discard();
    release.join().unwrap();
    assert!(!dest.exists(), "the copy of the tree must not outlive the run");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn removing_a_tree_that_cannot_go_reports_it_after_a_bounded_wait() {
    let dir = scratch("remove-held");
    std::fs::write(dir.join("locked.txt"), "x").unwrap();
    let held = hold_folder(&dir);
    let started = std::time::Instant::now();
    assert!(!remove_tree(&dir), "a folder somebody holds is reported as not removed");
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "the wait is bounded");
    drop(held);
    assert!(remove_tree(&dir));
    assert!(!dir.exists());
    assert!(remove_tree(&dir), "a folder that is already gone counts as removed");
}

/// A reader that answers what it is told, to feed the snapshot lists real git would never write.
struct Listing { top: PathBuf, names: Vec<u8>, truncated: bool }
impl GitReader for Listing {
    fn status(&self, _dir: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> { Err("not used".into()) }
    fn toplevel(&self, _dir: &Path, _stop: &AtomicBool) -> Result<PathBuf, String> { Ok(self.top.clone()) }
    fn list_files(&self, _root: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> { Ok(GitOutput { bytes: self.names.clone(), truncated: self.truncated }) }
}

fn nul_list(names: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in names { out.extend_from_slice(n.as_bytes()); out.push(0); }
    out
}

#[test]
fn a_list_that_was_cut_or_is_absurdly_long_is_too_big_and_writes_nothing() {
    let top = scratch("listing");
    write(&top, "a.txt", "a");
    let dest = dest_for("listing-dest");
    let cut = Listing { top: top.clone(), names: nul_list(&["a.txt"]), truncated: true };
    assert!(matches!(take(&cut, &top, &dest, &no_stop()), Outcome::Unavailable(w) if w.contains("demasiado grande")));
    assert!(!dest.exists());
    let limits = Limits { max_files: 2, max_bytes: u64::MAX };
    let long = Listing { top: top.clone(), names: nul_list(&["g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8", "g9"]), truncated: false };
    assert!(matches!(take_with(&long, &top, &dest, limits, &no_stop(), &|_, _| {}), Outcome::Unavailable(w) if w.contains("demasiado grande")), "more than four times the limit is refused even if every name is a file that no longer exists");
    assert!(!dest.exists());
    let fine = Listing { top: top.clone(), names: nul_list(&["a.txt", "g1", "g2", "g3", "g4", "g5", "g6", "g7"]), truncated: false };
    assert!(matches!(take_with(&fine, &top, &dest, Limits { max_files: 2, max_bytes: u64::MAX }, &no_stop(), &|_, _| {}), Outcome::Ready(_)), "exactly four times the limit is still looked at (the rest are files that no longer exist)");
    let _ = std::fs::remove_dir_all(&top);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn names_that_could_leave_the_tree_are_refused_one_by_one_and_the_rest_is_copied() {
    let top = scratch("hostile");
    write(&top, "a.txt", "a");
    let outside = scratch("hostile-outside");
    write(&outside, "evil.txt", "evil");
    let dest = dest_for("hostile-dest");
    let hostile = ["a.txt", "../evil.txt", "sub/../x.txt", "C:/Windows/win.ini", "a\\b.txt", "./a.txt", "sub//y.txt", "/abs.txt"];
    let reader = Listing { top: top.clone(), names: nul_list(&hostile), truncated: false };
    let outcome = take(&reader, &top, &dest, &no_stop());
    let Outcome::Partial(snapshot) = outcome else { panic!("expected partial, got {outcome:?}") };
    assert_eq!(snapshot.errors.len(), 7, "{:?}", snapshot.errors);
    assert!(snapshot.errors.iter().all(|e| e.contains("nombre no válido")));
    assert_eq!(files_under(&dest), vec!["a.txt"]);
    assert!(!dest.parent().unwrap().join("evil.txt").exists() && !dest.join("..").join("evil.txt").exists());
    let _ = std::fs::remove_dir_all(&top);
    let _ = std::fs::remove_dir_all(&outside);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_changing_file_is_looked_at_exactly_twice() {
    let dir = repo("twice", &[("m.txt", "m\n")]);
    let dest = dest_for("twice-dest");
    let attempts = std::sync::Mutex::new(Vec::<usize>::new());
    let outcome = take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, attempt| {
        use std::io::Write;
        attempts.lock().unwrap().push(attempt);
        let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
        f.write_all(b"x").unwrap();
    });
    assert_eq!(outcome, Outcome::Unstable);
    assert_eq!(*attempts.lock().unwrap(), vec![0, 1], "the first try and one retry, never a third");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_stop_request_in_the_middle_of_the_copy_abandons_it_and_removes_what_was_written() {
    let dir = repo("midstop", &[("a.txt", "a"), ("b.txt", "b"), ("c.txt", "c")]);
    let dest = dest_for("midstop-dest");
    let stop = AtomicBool::new(false);
    let outcome = take_with(&SystemGit, &dir, &dest, Limits::default(), &stop, &|_, _| { stop.store(true, std::sync::atomic::Ordering::SeqCst); });
    assert!(matches!(outcome, Outcome::Unavailable(w) if w.contains("detenida")));
    assert!(!dest.exists(), "nothing half-written is left");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_file_that_vanishes_before_its_turn_is_an_error_and_never_a_silent_green() {
    let dir = repo("vanish", &[("a.txt", "a\n"), ("z.txt", "z\n")]);
    let dest = dest_for("vanish-dest");
    let victim = dir.join("z.txt");
    let outcome = take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, _| { if p.ends_with("a.txt") { let _ = std::fs::remove_file(&victim); } });
    let Outcome::Partial(snapshot) = outcome else { panic!("expected partial, got {outcome:?}") };
    assert_eq!(snapshot.files, 1);
    assert_eq!(snapshot.errors.len(), 1, "{:?}", snapshot.errors);
    assert!(snapshot.errors[0].contains("z.txt"), "{:?}", snapshot.errors);
    assert_eq!(snapshot.deleted, 0, "it was there when the list was made: it is not a deletion");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_file_changed_after_its_copy_while_later_files_are_still_copied_makes_the_run_unstable() {
    let dir = repo("late", &[("a.txt", "a\n"), ("z.txt", "z\n")]);
    let dest = dest_for("late-dest");
    let outcome = take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, _| {
        if p.ends_with("z.txt") {
            use std::io::Write;
            std::fs::OpenOptions::new().append(true).open(dir.join("a.txt")).unwrap().write_all(b"late").unwrap();
        }
    });
    assert_eq!(outcome, Outcome::Unstable, "a point-in-time copy is not one if an earlier file moved afterwards");
    assert!(!dest.exists());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn a_folder_swapped_for_a_junction_during_the_copy_never_leaks_files_from_outside_the_tree() {
    let outside = scratch("swap-out");
    std::fs::write(outside.join("t.txt"), "SECRET").unwrap();
    let dir = repo("swap", &[("a.txt", "a\n"), ("sub/t.txt", "t\n")]);
    let dest = dest_for("swap-dest");
    let outcome = take_with(&SystemGit, &dir, &dest, Limits::default(), &no_stop(), &|p, _| {
        let sub = dir.join("sub");
        let is_real_dir = std::fs::symlink_metadata(&sub).map(|m| m.is_dir() && !m.file_type().is_symlink() && !{ use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }).unwrap_or(false);
        if p.ends_with("a.txt") && is_real_dir {
            std::fs::remove_dir_all(&sub).unwrap();
            let _ = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &sub.to_string_lossy(), &outside.to_string_lossy()]).output();
        }
    });
    let leaked = std::fs::read_to_string(dest.join("sub").join("t.txt")).map(|s| s.contains("SECRET")).unwrap_or(false);
    assert!(!leaked, "{outcome:?}");
    assert!(!matches!(outcome, Outcome::Ready(_)), "a copy that had to drop a file is never complete: {outcome:?}");
    let _ = std::process::Command::new("cmd").args(["/c", "rmdir", &dir.join("sub").to_string_lossy()]).output();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn a_name_the_system_refuses_to_measure_is_an_error_and_only_a_missing_file_is_a_deletion() {
    let top = scratch("measure");
    write(&top, "ok.txt", "ok");
    let dest = dest_for("measure-dest");
    let reader = Listing { top: top.clone(), names: nul_list(&["ok.txt", "gone.txt", "bad*name.txt"]), truncated: false };
    let outcome = take(&reader, &top, &dest, &no_stop());
    let Outcome::Partial(snapshot) = outcome else { panic!("expected partial, got {outcome:?}") };
    assert_eq!(snapshot.deleted, 1, "only gone.txt is a deletion");
    assert_eq!(snapshot.errors.len(), 1, "{:?}", snapshot.errors);
    assert!(snapshot.errors[0].contains("bad*name.txt"));
    let _ = std::fs::remove_dir_all(&top);
    let _ = std::fs::remove_dir_all(dest.parent().unwrap());
}

#[test]
fn a_destination_that_is_a_file_is_refused_for_what_it_is() {
    let dir = repo("destfile", &[("a.txt", "a\n")]);
    let holder = scratch("destfile-holder");
    let dest = holder.join("copy");
    std::fs::write(&dest, "i am a file").unwrap();
    let outcome = take(&SystemGit, &dir, &dest, &no_stop());
    assert!(matches!(&outcome, Outcome::Unavailable(why) if why.contains("ya existe")), "{outcome:?}");
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "i am a file", "and it is left alone");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&holder);
}
