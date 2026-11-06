use super::baseline::*;
use super::git::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub(super) struct FakeGit {
    pub head: Mutex<Result<Option<String>, String>>,
    pub order: Mutex<Vec<&'static str>>,
    pub answer: Mutex<Result<GitOutput, String>>,
    pub calls: AtomicUsize,
    pub dirs: Mutex<Vec<PathBuf>>,
}
impl FakeGit {
    pub fn with(bytes: &[u8]) -> FakeGit {
        FakeGit { order: Mutex::new(vec![]), head: Mutex::new(Ok(None)), answer: Mutex::new(Ok(GitOutput { bytes: bytes.to_vec(), truncated: false })), calls: AtomicUsize::new(0), dirs: Mutex::new(vec![]) }
    }
    pub fn failing(message: &str) -> FakeGit {
        FakeGit { order: Mutex::new(vec![]), head: Mutex::new(Ok(None)), answer: Mutex::new(Err(message.to_string())), calls: AtomicUsize::new(0), dirs: Mutex::new(vec![]) }
    }
    pub fn calls(&self) -> usize { self.calls.load(Ordering::SeqCst) }
}
impl GitReader for FakeGit {
    fn head(&self, _dir: &Path, _stop: &AtomicBool) -> Result<Option<String>, String> {
        self.order.lock().unwrap().push("head");
        self.head.lock().unwrap().clone()
    }
    fn status(&self, dir: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.order.lock().unwrap().push("status");
        self.dirs.lock().unwrap().push(dir.to_path_buf());
        self.answer.lock().unwrap().clone()
    }
}

pub(super) fn go(git: &dyn GitReader, dir: &Path) -> Baseline { capture(git, dir, &AtomicBool::new(false)) }

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-baseline-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A porcelain v2 `-z` listing: records are separated by NUL.
fn listing(records: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records { out.extend_from_slice(r.as_bytes()); out.push(0); }
    out
}

fn pair(path: &str, status: &str) -> (String, String) { (path.to_string(), status.to_string()) }

// ---- parsing ---------------------------------------------------------------------------------------------------

#[test]
fn every_kind_of_record_gives_its_path_and_status() {
    let bytes = listing(&[
        "1 .M N... 100644 100644 100644 aaaaaaaa bbbbbbbb src/a.rs",
        "1 A. N... 000000 100644 100644 00000000 bbbbbbbb new.rs",
        "1 .D N... 100644 100644 000000 aaaaaaaa bbbbbbbb gone.rs",
        "u UU N... 100644 100644 100644 100644 aaaaaaaa bbbbbbbb cccccccc both.rs",
        "? untracked.txt",
    ]);
    assert_eq!(
        parse_status(&bytes),
        vec![pair("src/a.rs", ".M"), pair("new.rs", "A."), pair("gone.rs", ".D"), pair("both.rs", "UU"), pair("untracked.txt", "?")]
    );
}

#[test]
fn paths_with_spaces_and_unicode_are_kept_whole() {
    let bytes = listing(&[
        "1 .M N... 100644 100644 100644 aaaaaaaa bbbbbbbb src/ñandú dir/a b.rs",
        "? 日本語/ファイル name.txt",
        "? C:\\odd\\path with  two  spaces.txt",
    ]);
    assert_eq!(
        parse_status(&bytes),
        vec![pair("src/ñandú dir/a b.rs", ".M"), pair("日本語/ファイル name.txt", "?"), pair("C:\\odd\\path with  two  spaces.txt", "?")]
    );
}

#[test]
fn ignored_files_headers_unknown_and_broken_records_are_skipped() {
    let bytes = listing(&[
        "# branch.oid abc",
        "! ignored.log",
        "1 .M N... 100644 100644 100644 aaaaaaaa bbbbbbbb ok.rs",
        "1 .M N... 100644",
        "? ",
        "?",
        "",
        "z whatever",
        "u UU N... 100644 100644 100644 100644 aaaa bbbb",
    ]);
    assert_eq!(parse_status(&bytes), vec![pair("ok.rs", ".M")]);
    assert!(parse_status(b"").is_empty());
    assert!(parse_status(b"\0\0\0").is_empty());
}

#[test]
fn the_last_record_counts_even_without_its_closing_nul_and_bad_utf8_never_panics() {
    let mut bytes = b"? last.txt".to_vec();
    assert_eq!(parse_status(&bytes), vec![pair("last.txt", "?")]);
    bytes = listing(&["? ok.txt"]);
    bytes.extend_from_slice(b"? bad\xff\xfename.txt\0");
    let got = parse_status(&bytes);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], pair("ok.txt", "?"));
    assert!(got[1].0.starts_with("bad") && got[1].0.ends_with("name.txt"), "{:?}", got[1]);
}

#[test]
fn a_rename_record_keeps_its_new_path_and_skips_the_old_one() {
    let bytes = listing(&["2 R. N... 100644 100644 100644 aaaaaaaa bbbbbbbb R100 new/name.rs", "old/name.rs", "? after.txt"]);
    assert_eq!(parse_status(&bytes), vec![pair("new/name.rs", "R."), pair("after.txt", "?")]);
    // The old path is skipped by position, not by how it looks: this one looks exactly like an untracked record.
    let sneaky = listing(&["2 R. N... 100644 100644 100644 aaaaaaaa bbbbbbbb R100 new/name.rs", "? sneaky old name.txt", "? after.txt"]);
    assert_eq!(parse_status(&sneaky), vec![pair("new/name.rs", "R."), pair("after.txt", "?")]);
}

// ---- capturing -------------------------------------------------------------------------------------------------

#[test]
fn a_baseline_adds_the_size_and_modification_time_of_the_files_that_exist() {
    let dir = scratch("stat");
    std::fs::write(dir.join("a.txt"), "12345").unwrap();
    std::fs::create_dir_all(dir.join("sub dir")).unwrap();
    std::fs::write(dir.join("sub dir").join("ñ.txt"), "").unwrap();
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    let git = FakeGit::with(&listing(&[
        "? a.txt",
        "? sub dir/ñ.txt",
        "1 .D N... 100644 100644 000000 aaaaaaaa bbbbbbbb gone.txt",
        "? folder",
    ]));
    let b = go(&git, &dir);
    assert_eq!(b.unavailable, None);
    assert!(!b.truncated);
    assert_eq!(b.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), vec!["a.txt", "sub dir/ñ.txt", "gone.txt", "folder"]);
    assert_eq!(b.entries[0].size, Some(5));
    assert!(b.entries[0].mtime_ms.is_some_and(|m| m > 1_000_000_000_000), "{:?}", b.entries[0].mtime_ms);
    assert_eq!(b.entries[1].size, Some(0));
    assert_eq!((b.entries[2].size, b.entries[2].mtime_ms), (None, None), "deleted: nothing to measure");
    assert_eq!((b.entries[3].size, b.entries[3].mtime_ms), (None, None), "a folder is not a regular file");
    assert_eq!(git.calls(), 1);
    assert_eq!(git.dirs.lock().unwrap().as_slice(), &[dir.clone()]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_tree_is_a_real_empty_baseline_and_not_an_unavailable_one() {
    let dir = scratch("clean");
    let b = go(&FakeGit::with(b""), &dir);
    assert_eq!(b, Baseline::default());
    assert!(b.entries.is_empty() && b.unavailable.is_none() && !b.truncated);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failing_git_or_a_missing_folder_is_unavailable_and_a_missing_folder_never_reaches_git() {
    let dir = scratch("fail");
    let b = go(&FakeGit::failing("no es un repositorio git"), &dir);
    assert_eq!(b.unavailable.as_deref(), Some("no es un repositorio git"));
    assert!(b.entries.is_empty());
    let git = FakeGit::with(b"? a.txt\0");
    let missing = dir.join("not-there");
    let b = go(&git, &missing);
    assert!(b.unavailable.is_some(), "{b:?}");
    assert_eq!(git.calls(), 0, "no folder, no git");
    let file = dir.join("plain.txt");
    std::fs::write(&file, "x").unwrap();
    assert!(go(&git, &file).unavailable.is_some(), "a file is not a project folder");
    assert_eq!(git.calls(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_cut_listing_is_marked_and_still_gives_what_it_has() {
    let dir = scratch("cut");
    let git = FakeGit::with(b"");
    *git.answer.lock().unwrap() = Ok(GitOutput { bytes: listing(&["? a.txt", "? b.txt"]), truncated: true });
    let b = go(&git, &dir);
    assert!(b.truncated);
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.unavailable, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn more_than_the_limit_of_entries_is_cut_and_marked() {
    let dir = scratch("many");
    let records: Vec<String> = (0..MAX_ENTRIES + 25).map(|i| format!("? f{i}.txt")).collect();
    let refs: Vec<&str> = records.iter().map(String::as_str).collect();
    let b = go(&FakeGit::with(&listing(&refs)), &dir);
    assert_eq!(b.entries.len(), MAX_ENTRIES);
    assert!(b.truncated);
    assert_eq!(b.entries[0].path, "f0.txt");
    let exact: Vec<String> = (0..MAX_ENTRIES).map(|i| format!("? f{i}.txt")).collect();
    let refs: Vec<&str> = exact.iter().map(String::as_str).collect();
    let b = go(&FakeGit::with(&listing(&refs)), &dir);
    assert_eq!((b.entries.len(), b.truncated), (MAX_ENTRIES, false), "exactly the limit is not cut");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- real git --------------------------------------------------------------------------------------------------

fn git_in(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn the_real_reader_lists_modified_new_and_awkwardly_named_files() {
    let dir = scratch("real");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("tracked.txt"), "one\n").unwrap();
    std::fs::write(dir.join("gone.txt"), "x\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "c"]);
    std::fs::write(dir.join("tracked.txt"), "one\ntwo\n").unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    std::fs::create_dir_all(dir.join("sub dir")).unwrap();
    std::fs::write(dir.join("sub dir").join("ñandú nuevo.txt"), "hola").unwrap();
    std::fs::write(dir.join("new.txt"), "n").unwrap();
    std::fs::write(dir.join(".gitignore"), "ignored.log\n").unwrap();
    std::fs::write(dir.join("ignored.log"), "i").unwrap();
    let b = go(&SystemGit, &dir);
    assert_eq!(b.unavailable, None, "{b:?}");
    let mut found: Vec<(String, String)> = b.entries.iter().map(|e| (e.path.clone(), e.status.clone())).collect();
    found.sort();
    assert_eq!(found, vec![
        pair(".gitignore", "?"), pair("gone.txt", ".D"), pair("new.txt", "?"), pair("sub dir/ñandú nuevo.txt", "?"), pair("tracked.txt", ".M"),
    ]);
    let tracked = b.entries.iter().find(|e| e.path == "tracked.txt").unwrap();
    assert_eq!(tracked.size, Some(8));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_reader_says_so_outside_a_repository_and_leaves_the_tree_untouched() {
    let dir = scratch("norepo");
    std::fs::write(dir.join("a.txt"), "x").unwrap();
    let b = go(&SystemGit, &dir);
    assert!(b.unavailable.is_some(), "{b:?}");
    assert!(b.entries.is_empty());
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["a.txt"], "reading must not create anything");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_reader_runs_no_program_the_repository_asks_for_and_does_not_touch_the_index() {
    let dir = scratch("hostile");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "x\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "c"]);
    let marker = dir.join("MARKER.txt");
    let program = format!("echo ran > \"{}\"", marker.to_string_lossy().replace('\\', "/"));
    git_in(&dir, &["config", "core.fsmonitor", &program]);
    std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
    let index_before = std::fs::read(dir.join(".git").join("index")).unwrap();
    let b = go(&SystemGit, &dir);
    assert!(b.entries.iter().any(|e| e.path == "a.txt"), "{b:?}");
    assert!(!marker.exists(), "the fsmonitor program of the repository must not run");
    let index_after = std::fs::read(dir.join(".git").join("index")).unwrap();
    assert_eq!(index_before, index_after, "reading the state must not rewrite the index");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_project_that_is_a_subfolder_of_the_repository_measures_files_from_the_repository_root() {
    let dir = scratch("mono");
    git_in(&dir, &["init", "-q"]);
    std::fs::create_dir_all(dir.join("packages").join("app")).unwrap();
    std::fs::write(dir.join("packages").join("app").join("a.txt"), "one\n").unwrap();
    std::fs::write(dir.join("root.txt"), "r\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "c"]);
    std::fs::write(dir.join("packages").join("app").join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(dir.join("root.txt"), "changed outside the project\n").unwrap();
    let project = dir.join("packages").join("app");
    let b = go(&SystemGit, &project);
    assert_eq!(b.unavailable, None, "{b:?}");
    let a = b.entries.iter().find(|e| e.path == "packages/app/a.txt").unwrap_or_else(|| panic!("{b:?}"));
    assert_eq!(a.size, Some(8), "measured at the real file, not at <project>/packages/app/a.txt");
    assert!(a.mtime_ms.is_some());
    let root = b.entries.iter().find(|e| e.path == "root.txt").expect("changes outside the project folder are listed too");
    assert_eq!(root.size, Some(28));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_filter_defined_by_the_repository_is_never_run_and_says_so() {
    let dir = scratch("filter");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "aaaa\n").unwrap();
    std::fs::write(dir.join(".gitattributes"), "a.txt filter=x\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "c"]);
    let marker = dir.join("MARKER.txt");
    let program = format!("echo ran >> \"{}\"", marker.to_string_lossy().replace('\\', "/"));
    git_in(&dir, &["config", "filter.x.clean", &program]);
    std::fs::write(dir.join("a.txt"), "bbbb\n").unwrap();
    let b = go(&SystemGit, &dir);
    assert!(!marker.exists(), "a clean filter from the repository's config must not run");
    let why = b.unavailable.expect("a repository with its own filters has no baseline");
    assert!(why.contains("filter"), "{why}");
    assert!(b.entries.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_filter_pulled_in_through_an_include_is_found_too_and_ordinary_config_is_fine() {
    let dir = scratch("include");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("extra.config"), "[filter \"y\"]\n\tclean = whatever\n").unwrap();
    git_in(&dir, &["config", "include.path", "../extra.config"]);
    let b = go(&SystemGit, &dir);
    assert!(b.unavailable.as_deref().is_some_and(|w| w.contains("filter")), "{b:?}");
    let ok = scratch("plain");
    git_in(&ok, &["init", "-q"]);
    git_in(&ok, &["config", "core.autocrlf", "false"]);
    git_in(&ok, &["config", "user.name", "someone"]);
    std::fs::write(ok.join("n.txt"), "n").unwrap();
    let b = go(&SystemGit, &ok);
    assert_eq!(b.unavailable, None, "{b:?}");
    assert_eq!(b.entries.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(ok);
}

#[test]
fn a_stop_request_abandons_the_read_instead_of_waiting_for_git() {
    let dir = scratch("stopped");
    let git = FakeGit::with(b"? a.txt\0");
    let stop = std::sync::atomic::AtomicBool::new(true);
    let b = capture(&git, &dir, &stop);
    assert!(b.unavailable.is_some(), "{b:?}");
    assert_eq!(git.calls(), 0, "already stopped: not even one git call");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_reader_gives_up_at_once_when_asked_to_stop() {
    let dir = scratch("realstop");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "x").unwrap();
    let stop = AtomicBool::new(true);
    let started = std::time::Instant::now();
    let err = SystemGit.status(&dir, &stop).unwrap_err();
    assert!(err.contains("detenid"), "{err}");
    assert!(SystemGit.toplevel(&dir, &stop).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_baseline_remembers_the_commit_the_tree_was_on_and_none_before_the_first_commit() {
    let dir = scratch("head");
    let git = FakeGit::with(b"");
    *git.head.lock().unwrap() = Ok(Some("0123456789abcdef0123456789abcdef01234567".into()));
    assert_eq!(go(&git, &dir).head.as_deref(), Some("0123456789abcdef0123456789abcdef01234567"));
    *git.head.lock().unwrap() = Ok(None);
    let unborn = go(&git, &dir);
    assert_eq!((unborn.head, unborn.unavailable), (None, None), "no commit yet is a real answer");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_baseline_whose_head_cannot_be_read_is_unavailable_with_the_reason() {
    let dir = scratch("headfail");
    let git = FakeGit::with(b"? a.txt\0");
    *git.head.lock().unwrap() = Err("git se colgó".into());
    let b = go(&git, &dir);
    assert_eq!(b.unavailable.as_deref(), Some("git se colgó"));
    assert!(b.entries.is_empty() && b.head.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_reader_gives_the_head_and_the_files_two_commits_differ_in() {
    let dir = scratch("realhead");
    git_in(&dir, &["init", "-q"]);
    let stop = AtomicBool::new(false);
    assert_eq!(SystemGit.head(&dir, &stop), Ok(None), "an empty repository has no head");
    std::fs::write(dir.join("a.txt"), "one\n").unwrap();
    std::fs::write(dir.join("gone.txt"), "x\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "one"]);
    let first = SystemGit.head(&dir, &stop).unwrap().unwrap();
    assert!(first.len() == 40 && first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
    std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(dir.join("ñandú nuevo.txt"), "n").unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "two"]);
    let second = SystemGit.head(&dir, &stop).unwrap().unwrap();
    assert_ne!(first, second);
    let listing = SystemGit.changed_between(&dir, &first, &second, &stop).unwrap();
    let mut names: Vec<String> = listing.bytes.split(|b| *b == 0).filter(|r| !r.is_empty()).map(|r| String::from_utf8_lossy(r).into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["A", "D", "M", "a.txt", "gone.txt", "ñandú nuevo.txt"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_commit_ids_reach_git_when_two_commits_are_compared() {
    let dir = scratch("badids");
    git_in(&dir, &["init", "-q"]);
    let stop = AtomicBool::new(false);
    let good = "0123456789abcdef0123456789abcdef01234567";
    for bad in ["", "HEAD", "HEAD~1", "--output=x", "-p", "0123456789abcdef0123456789abcdef0123456", "0123456789ABCDEF0123456789ABCDEF01234567", "main", "a b", "0123456789abcdef0123456789abcdef01234567\n--stat"] {
        assert!(SystemGit.changed_between(&dir, bad, good, &stop).is_err(), "from {bad:?}");
        assert!(SystemGit.changed_between(&dir, good, bad, &stop).is_err(), "to {bad:?}");
    }
    assert!(SystemGit.changed_between(&dir, good, good, &AtomicBool::new(true)).is_err(), "a stop request");
    assert!(SystemGit.head(&dir, &AtomicBool::new(true)).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_full_lower_case_commit_ids_are_commit_ids() {
    let sha1 = "0123456789abcdef0123456789abcdef01234567";
    let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert!(is_commit_id(sha1) && is_commit_id(sha256));
    for bad in ["", "abc", &sha1[..39], &sha1[1..], &sha256[..63], "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0", "0123456789ABCDEF0123456789abcdef01234567", "g123456789abcdef0123456789abcdef01234567", "0123456789abcdef0123456789abcdef0123456 ", "0123456789abcdef0123456789abcdef0123456-"] {
        assert!(!is_commit_id(bad), "{bad:?}");
    }
    assert_eq!(head_id(format!("{sha1}\n").as_bytes()), Ok(sha1.to_string()));
    assert!(head_id(b"HEAD\n").is_err() && head_id(b"").is_err() && head_id(b"--output=x").is_err());
}

#[test]
fn git_failing_to_read_the_head_or_to_compare_is_an_error_not_an_empty_answer() {
    let stop = AtomicBool::new(false);
    let outside = scratch("notarepo");
    assert!(SystemGit.head(&outside, &stop).is_err(), "not a repository");
    let ghost = "0123456789abcdef0123456789abcdef01234567";
    assert!(SystemGit.changed_between(&outside, ghost, ghost, &stop).is_err());
    let repo = scratch("ghostids");
    git_in(&repo, &["init", "-q"]);
    assert!(SystemGit.changed_between(&repo, ghost, ghost, &stop).is_err(), "commits that do not exist");
    let _ = std::fs::remove_dir_all(outside);
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn a_value_that_is_not_a_commit_id_never_reaches_git_even_beside_a_real_one() {
    let dir = scratch("realbeside");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "x\n").unwrap();
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "one"]);
    let stop = AtomicBool::new(false);
    let real = SystemGit.head(&dir, &stop).unwrap().unwrap();
    for bad in ["--output=pwned.txt", "HEAD", "-p"] {
        assert!(SystemGit.changed_between(&dir, bad, &real, &stop).is_err(), "from {bad}");
        assert!(SystemGit.changed_between(&dir, &real, bad, &stop).is_err(), "to {bad}");
    }
    assert!(!dir.join("pwned.txt").exists(), "git was never given the option");
    assert!(SystemGit.changed_between(&dir, &real, &real, &stop).unwrap().bytes.is_empty(), "the same commit differs in nothing");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tree_is_read_before_the_head_so_a_commit_in_between_shows_as_a_moved_branch() {
    let dir = scratch("order");
    let git = FakeGit::with(b"");
    let _ = go(&git, &dir);
    assert_eq!(*git.order.lock().unwrap(), vec!["status", "head"]);
    let _ = std::fs::remove_dir_all(dir);
}
