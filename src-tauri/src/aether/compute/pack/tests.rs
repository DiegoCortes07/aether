use super::*;
use crate::aether::workspace::{Runner, SystemRunner};
use std::{fs, io::Write as _, path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Repo(PathBuf);
impl Drop for Repo { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn repo() -> Repo {
    let dir = std::env::temp_dir().join(format!("aether-compute-pack-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    Repo(dir)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").args(args).current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(output.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(dir: &Path, name: &str, data: &[u8], message: &str) -> String {
    fs::write(dir.join(name), data).unwrap();
    git(dir, &["add", "--", name]);
    let output = Command::new("git").args(["-c", "user.name=Pack Fixture", "-c", "user.email=pack@example.invalid", "commit", "--quiet", "-m", message])
        .current_dir(dir).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(output.status.success(), "fixture commit failed: {}", String::from_utf8_lossy(&output.stderr));
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn exact_initial_and_incremental_packs_are_deterministic_and_leave_checkout_unchanged() {
    let repo = repo();
    let base = commit(&repo.0, "base.txt", b"Documentation: version https://git-lfs.github.com/spec/v1\n", "base");
    let head = commit(&repo.0, "head.txt", b"head\n", "head");
    let runner = SystemRunner;
    let before = git(&repo.0, &["status", "--porcelain", "--untracked-files=all"]);
    let ref_before = git(&repo.0, &["show-ref", "--heads"]);
    let first = prepare(&runner, &repo.0, &head, None).unwrap();
    let again = prepare(&runner, &repo.0, &head, None).unwrap();
    assert_eq!(first.bytes, again.bytes, "identical commit and base produce identical pack bytes");
    assert_eq!(first.sha256, again.sha256);
    assert_eq!(first.commits, 2, "initial transfer includes full reachable history");
    assert!(first.bytes.starts_with(b"PACK"));
    assert!(first.bytes.len() <= MAX_PACKAGE_BYTES);
    let incremental = prepare(&runner, &repo.0, &head, Some(&base)).unwrap();
    assert_eq!(incremental.commits, 1, "incremental transfer excludes the known ancestor");
    assert!(incremental.bytes.starts_with(b"PACK"));
    assert_eq!(git(&repo.0, &["status", "--porcelain", "--untracked-files=all"]), before);
    assert_eq!(git(&repo.0, &["show-ref", "--heads"]), ref_before);
    assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]), head);
}

#[test]
fn invalid_or_non_ancestor_base_is_refused_before_pack_creation() {
    let repo = repo();
    let root = commit(&repo.0, "base.txt", b"base\n", "base");
    git(&repo.0, &["switch", "--quiet", "-c", "other", &root]);
    let foreign = commit(&repo.0, "foreign.txt", b"foreign\n", "foreign branch");
    git(&repo.0, &["switch", "--quiet", "main"]);
    let head = commit(&repo.0, "head.txt", b"head\n", "head");
    assert!(prepare(&SystemRunner, &repo.0, &head, Some(&foreign)).is_err());
    assert!(prepare(&SystemRunner, &repo.0, &head, Some("0123456789abcdef0123456789abcdef0123456A")).is_err());
    assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]), head);
}

#[test]
fn sensitive_history_and_git_lfs_pointer_are_refused() {
    let sensitive_repo = repo();
    let sensitive = commit(&sensitive_repo.0, ".env.production", b"PUBLIC_FIXTURE=not-a-secret\n", "sensitive path fixture");
    let err = prepare_detailed(&SystemRunner, &sensitive_repo.0, &sensitive, None).unwrap_err();
    assert_eq!(
        err,
        PackError::Safety(crate::aether::push_safety::OutgoingFailure::SensitivePath {
            commit: sensitive[..8].to_owned(),
            path: ".env.production".into(),
        })
    );
    let rendered = prepare(&SystemRunner, &sensitive_repo.0, &sensitive, None).unwrap_err();
    assert!(rendered.contains(&sensitive[..8]) && rendered.contains(".env.production"), "{rendered}");

    let lfs_repo = repo();
    let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef\nsize 9\n";
    let lfs = commit(&lfs_repo.0, "weights.bin", pointer, "LFS pointer fixture");
    assert_eq!(prepare_detailed(&SystemRunner, &lfs_repo.0, &lfs, None).unwrap_err(), PackError::Lfs);
}

/// A pointer cannot travel: the VM would build with the pointer instead of the file.
#[test]
fn a_git_lfs_pointer_is_found_wherever_it_is_in_what_leaves() {
    let repo = repo();
    let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef\nsize 9\n";
    let adds = commit(&repo.0, "weights.bin", pointer, "adds it");
    let keeps = commit(&repo.0, "a.txt", b"a\n", "keeps it");
    git(&repo.0, &["rm", "--quiet", "weights.bin"]);
    let removes = commit(&repo.0, "b.txt", b"b\n", "removes it");
    let after = commit(&repo.0, "c.txt", b"c\n", "after it");
    let refusal = |tip: &str, base: Option<&str>| prepare_detailed(&SystemRunner, &repo.0, tip, base).err();
    assert_eq!(refusal(&after, None), Some(PackError::Lfs), "in the first commit of all, and gone from the last");
    assert_eq!(refusal(&keeps, Some(&adds)), Some(PackError::Lfs), "no commit that leaves adds it, and all of them hold it");
    assert_eq!(refusal(&after, Some(&adds)), Some(PackError::Lfs), "one that leaves holds it, and another removes it");
    assert_eq!(refusal(&removes, Some(&keeps)), None, "the only one that leaves removes it");
    assert_eq!(refusal(&after, Some(&removes)), None, "it was never in what leaves");

    // One that neither side of a merge has.
    git(&repo.0, &["switch", "--quiet", "-c", "side", &removes]);
    let side = commit(&repo.0, "side.txt", b"side\n", "side");
    git(&repo.0, &["switch", "--quiet", "main"]);
    git(&repo.0, &["-c", "user.name=Pack Fixture", "-c", "user.email=pack@example.invalid", "merge", "--quiet", "--no-commit", &side]);
    let merge = commit(&repo.0, "merged.bin", pointer, "merge");
    assert_eq!(git(&repo.0, &["rev-list", "--count", "--merges", &merge]), "1");
    assert_eq!(refusal(&merge, Some(&removes)), Some(PackError::Lfs));
}

/// `count` commits in a row, made in one go.
fn long_branch(dir: &Path, count: usize) {
    let stream: String = (0..count).map(|i| {
        let text = format!("{i}\n");
        format!("commit refs/heads/long\ncommitter F <f@example.invalid> {} +0000\ndata 2\nc\nM 100644 inline n.txt\ndata {}\n{text}\n",
            1_700_000_000 + i, text.len())
    }).collect();
    let mut import = Command::new("git").args(["fast-import", "--quiet"]).current_dir(dir).stdin(Stdio::piped()).spawn().unwrap();
    import.stdin.take().unwrap().write_all(stream.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
}

#[test]
fn a_long_branch_leaves_whole_up_to_its_own_limit() {
    let repo = repo();
    long_branch(&repo.0, 1025);
    let tip = |name: &str| git(&repo.0, &["rev-parse", name]);
    assert_eq!(prepare(&SystemRunner, &repo.0, &tip("long~1"), None).unwrap().commits, 1024);
    assert_eq!(prepare(&SystemRunner, &repo.0, &tip("long"), Some(&tip("long~1024"))).unwrap().commits, 1024);
    assert_eq!(prepare_detailed(&SystemRunner, &repo.0, &tip("long"), None).unwrap_err(),
        PackError::Safety(OutgoingFailure::TooManyCommits { limit: 1024 }));
}

#[test]
fn pack_prepare_handles_over_64kib_name_only_listing_via_long_readonly_git() {
    let repo = repo();
    let base = commit(&repo.0, "base.txt", b"base\n", "base");
    for i in 0..850 {
        let rel = format!("dir_long_name_for_listing_{:03}/nested_subpath/file_{:04}.txt", i / 20, i);
        let full = repo.0.join(&rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(&full, b"ok\n").unwrap();
    }
    git(&repo.0, &["add", "."]);
    let out = Command::new("git")
        .args(["-c", "user.name=Pack Fixture", "-c", "user.email=pack@example.invalid", "commit", "--quiet", "-m", "many files"])
        .current_dir(&repo.0)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success());
    let head = git(&repo.0, &["rev-parse", "HEAD"]);
    let pkg = prepare(&SystemRunner, &repo.0, &head, Some(&base)).expect(">64 KiB name-only must succeed");
    assert_eq!(pkg.commits, 1);
    assert!(pkg.bytes.starts_with(b"PACK"));
}

#[test]
fn unavailable_pack_capture_fails_closed_without_returning_partial_bytes() {
    struct NoPack;
    impl Runner for NoPack {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> { Err("fixture failure".into()) }
    }
    assert!(prepare(&NoPack, Path::new("/local/fixture"), "0123456789abcdef0123456789abcdef01234567", None).is_err());
}
