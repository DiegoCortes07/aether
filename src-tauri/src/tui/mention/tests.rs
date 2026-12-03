use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn inserts(found: &[Candidate]) -> Vec<&str> {
    found.iter().map(|c| c.insert.as_str()).collect()
}

fn sample() -> Vec<Candidate> {
    let terminals = vec![
        ("1a2b".to_owned(), Some("revisor".to_owned()), "claude".to_owned(), r"C:\proj".to_owned()),
        ("9z".to_owned(), None, "codex".to_owned(), r"C:\otro".to_owned()),
    ];
    // A mission's slug is the last component of its worktree path, spelled the way the platform spells it.
    #[cfg(windows)]
    let missions = vec![(r"C:\src\demo-worktrees\arreglo-login".to_owned(), r"C:\src\demo".to_owned())];
    #[cfg(unix)]
    let missions = vec![("/src/demo-worktrees/arreglo-login".to_owned(), "/src/demo".to_owned())];
    let files = vec!["src/main.rs".to_owned(), "docs/revisar.md".to_owned(), "README.md".to_owned(), "notas varias/a b.txt".to_owned()];
    candidates(&terminals, &missions, &files)
}

#[test]
fn terminals_come_first_then_missions_then_files_and_an_empty_word_lists_them_all() {
    assert_eq!(inserts(&matching(&sample(), "")), ["t-1a2b", "t-9z", "arreglo-login", "src/main.rs", "docs/revisar.md", "README.md", "\"notas varias/a b.txt\""]);
}

#[test]
fn a_terminal_is_found_by_its_ref_its_id_or_its_name_and_a_mission_by_its_slug() {
    let all = sample();
    assert_eq!(inserts(&matching(&all, "t-1")), ["t-1a2b"]);
    assert_eq!(inserts(&matching(&all, "9")), ["t-9z"], "by its id");
    assert_eq!(inserts(&matching(&all, "REV")), ["t-1a2b", "docs/revisar.md"], "by its name, ignoring case; a file whose name starts so follows");
    assert_eq!(inserts(&matching(&all, "arreglo")), ["arreglo-login"]);
    let revisor = &matching(&all, "rev")[0];
    assert_eq!(revisor.about, r"terminal «revisor» · claude · C:\proj");
}

#[test]
fn a_file_is_found_by_its_path_its_name_or_any_part_and_the_path_starts_first() {
    let files = ["lib/main.rs".to_owned(), "main.rs".to_owned(), "src/domain.rs".to_owned()];
    let all = candidates(&[], &[], &files);
    assert_eq!(inserts(&matching(&all, "main")), ["main.rs", "lib/main.rs", "src/domain.rs"], "path start, name start, anywhere");
    assert_eq!(inserts(&matching(&all, "\"ma")), ["main.rs", "lib/main.rs", "src/domain.rs"], "a typed quote is not part of the path");
    assert!(matching(&all, "zzz").is_empty());
}

#[test]
fn a_path_with_blanks_is_quoted_backslashes_are_slashes_and_what_cannot_be_typed_is_left_out() {
    assert_eq!(Candidate::file("notas varias/a b.txt").unwrap().insert, "\"notas varias/a b.txt\"");
    assert_eq!(Candidate::file(r"src\tui\mod.rs").unwrap().insert, "src/tui/mod.rs");
    assert!(Candidate::file("raro\u{1b}[31m.txt").is_none(), "a control character");
    assert!(Candidate::file("comilla\".txt").is_none(), "a quote could not be quoted");
    assert!(Candidate::terminal("con espacio", None, "x", "y").is_none());
    assert!(Candidate::mission(r"C:\w\No Es Slug", r"C:\repo").is_none(), "a worktree whose name is no slug");
}

#[test]
fn many_matches_are_bounded() {
    let files: Vec<String> = (0..MAX_SHOWN + 20).map(|n| format!("f{n}.rs")).collect();
    assert_eq!(matching(&candidates(&[], &[], &files), "f").len(), MAX_SHOWN);
}

#[test]
fn the_word_is_a_mention_only_when_its_at_starts_it_and_the_cursor_ends_it() {
    assert_eq!(word_at("mira @t-1", 9), Some((5, "t-1")));
    assert_eq!(word_at("@", 1), Some((0, "")));
    assert_eq!(word_at("una\n@rev", 8), Some((4, "rev")), "after a line break too");
    assert_eq!(word_at("ana@correo.es", 13), None, "an e-mail is no mention");
    assert_eq!(word_at("mira @t-1 y", 7), None, "the cursor is inside the word");
    assert_eq!(word_at("mira @t-1 y", 9), Some((5, "t-1")), "a blank after the cursor ends the word");
    let chip = char::from_u32(0xF0000).unwrap();
    assert_eq!(word_at(&format!("@a{chip}"), 6), None, "a chip is no part of a mention");
}

/// A fresh folder under the test temp dir, removed when dropped.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn scratch() -> Scratch {
    let dir = std::env::temp_dir().join(format!("aether-mentions-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}
fn touch(root: &Path, path: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

#[test]
fn the_walk_lists_four_levels_breadth_first_and_never_enters_the_skipped_folders() {
    let dir = scratch();
    for path in ["a.rs", "uno/b.rs", "uno/dos/c.rs", "uno/dos/tres/d.rs", "uno/dos/tres/cuatro/e.rs", "target/debug/x", "node_modules/m/i.js", ".git/HEAD", "src/.venv/v.py", "dist/o.js", "build/o", "__pycache__/c.pyc"] {
        touch(&dir.0, path);
    }
    assert_eq!(walk(&dir.0), ["a.rs", "uno/b.rs", "uno/dos/c.rs", "uno/dos/tres/d.rs"], "e.rs is five levels below");
}

#[test]
fn the_walk_keeps_at_most_two_thousand_files() {
    let dir = scratch();
    for n in 0..MAX_FILES + 5 {
        std::fs::write(dir.0.join(format!("f{n:05}.txt")), b"").unwrap();
    }
    let listed = walk(&dir.0);
    assert_eq!(listed.len(), MAX_FILES);
    assert_eq!(listed.first().map(String::as_str), Some("f00000.txt"));
}

#[test]
fn a_git_folder_lists_what_git_tracks_and_the_untracked_files_it_does_not_ignore() {
    let dir = scratch();
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&dir.0).output().unwrap();
    assert!(git(&["init", "-q"]).status.success());
    for path in ["src/main.rs", "a b.txt", "ignorado.log", "otra/x.txt"] {
        touch(&dir.0, path);
    }
    std::fs::write(dir.0.join(".gitignore"), "*.log\n").unwrap();
    assert!(git(&["add", "src/main.rs"]).status.success());
    let mut listed = list(&dir.0);
    listed.sort();
    assert_eq!(listed, [".gitignore", "a b.txt", "otra/x.txt", "src/main.rs"], "tracked and untracked, without what .gitignore ignores");
}

#[test]
fn files_are_listed_once_off_the_ui_thread_and_kept() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (release, gate) = channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let lister: Lister = {
        let (calls, gate) = (Arc::clone(&calls), Arc::clone(&gate));
        Arc::new(move |folder: &Path| {
            calls.fetch_add(1, Ordering::SeqCst);
            let _ = gate.lock().unwrap().recv();
            vec![format!("{}", folder.file_name().unwrap().to_string_lossy())]
        })
    };
    let mut files = Files::with_lister(lister);
    let folder = Path::new("carpeta");
    let started = Instant::now();
    let (first, arrived) = files.get(folder);
    assert!(first.is_empty() && !arrived, "nothing yet, and the caller did not wait");
    assert!(files.get(folder).0.is_empty());
    assert!(started.elapsed() < Duration::from_secs(1), "a listing that blocks never holds the caller");
    release.send(()).unwrap();
    let mut got = None;
    while started.elapsed() < Duration::from_secs(5) {
        let (list, arrived) = files.get(folder);
        if arrived {
            got = Some(list);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got.as_deref().map(Vec::as_slice), Some(["carpeta".to_owned()].as_slice()), "it came in");
    assert_eq!(*files.get(folder).0, ["carpeta"], "and is kept");
    assert!(!files.get(folder).1, "it came in once");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one listing for the folder");
}

#[test]
fn listing_a_repository_never_runs_the_fsmonitor_its_config_names() {
    // A folder's own git config may name an fsmonitor command, which a plain `git ls-files` runs. Typing `@` never does.
    let dir = scratch();
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&dir.0).output().unwrap();
    assert!(git(&["init", "-q"]).status.success());
    touch(&dir.0, "a.txt");
    let hook = dir.0.join("fsmon.sh");
    std::fs::write(&hook, "#!/bin/sh\necho ran > \"$PWD/marca.txt\"\nexit 1\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert!(git(&["add", "a.txt"]).status.success(), "git asks an fsmonitor only once there is an index");
    assert!(git(&["config", "core.fsmonitor", &hook.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")]).status.success());
    // The control: this git does run it.
    git(&["ls-files", "-z", "--cached", "--others", "--exclude-standard"]);
    assert!(dir.0.join("marca.txt").exists(), "the control: a plain ls-files runs the configured fsmonitor");
    std::fs::remove_file(dir.0.join("marca.txt")).unwrap();
    let mut listed = list(&dir.0);
    listed.sort();
    assert_eq!(listed, ["a.txt", "fsmon.sh"]);
    assert!(!dir.0.join("marca.txt").exists(), "listing for `@` ran no command of the repository");
}
