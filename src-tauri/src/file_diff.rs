//! Read-only diff of one file a session touched, plus the "open in editor" launcher.
//!
//! Radar's events carry a path and a `+N/-M` count, never the content, so the diff comes from git: the
//! file in the session's project compared with HEAD (staged and unstaged together). Nothing is written and
//! nothing the repository configures can run: the shared `SystemRunner` pins hooks and fsmonitor off, and
//! diffs are asked with `--no-ext-diff --no-textconv`.

use crate::aether::workspace::Runner;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// More than this many diff lines are cut (and said to be).
pub const MAX_LINES: usize = 4000;
/// Untracked files larger than this are not read.
const MAX_UNTRACKED_BYTES: u64 = 256 * 1024;
/// The same two limits when the whole file is asked for.
const MAX_WHOLE_LINES: usize = 100_000;
const MAX_WHOLE_BYTES: u64 = 1024 * 1024;
pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    /// "add" | "del" | "ctx" | "meta" (the "\ No newline at end of file" marker).
    pub kind: &'static str,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    /// Path relative to the project, with forward slashes.
    pub path: String,
    /// modified | added | deleted | untracked | unchanged | binary | notUtf8 | tooLarge | filtered | ignored | notRepo | missing
    pub state: &'static str,
    pub additions: u32,
    pub deletions: u32,
    pub truncated: bool,
    /// The first changed line in the new file, so the editor can open there.
    pub first_line: Option<u32>,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub root: PathBuf,
    pub abs: PathBuf,
    pub rel: String,
}

fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

/// Windows paths are case-insensitive; elsewhere they are not.
fn key(c: &std::path::Component) -> String {
    let s = c.as_os_str().to_string_lossy().into_owned();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

/// A file of the project, or an error. Never follows `..`, never leaves the project (symlinks included),
/// never opens anything under `.git`. The file itself may be gone (a deleted file still has a diff).
pub fn resolve(project: &str, path: &str) -> Result<Target, String> {
    const BAD: &str = "Ruta no válida.";
    if path.is_empty() || path.len() > 1024 || path.chars().any(|c| c.is_control()) {
        return Err(BAD.into());
    }
    let root = std::fs::canonicalize(project).map(strip_verbatim).map_err(|_| "El proyecto no existe.".to_owned())?;
    if !root.is_dir() {
        return Err("El proyecto no es una carpeta.".into());
    }
    let p = Path::new(path);
    let joined = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
    if joined.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(BAD.into());
    }
    // An existing file is judged by where it really is, so a symlink out of the project does not pass.
    let abs = std::fs::canonicalize(&joined).map(strip_verbatim).unwrap_or(joined);
    let root_parts: Vec<_> = root.components().collect();
    let abs_parts: Vec<_> = abs.components().collect();
    if abs_parts.len() <= root_parts.len() || !root_parts.iter().zip(&abs_parts).all(|(a, b)| key(a) == key(b)) {
        return Err("Ese archivo está fuera del proyecto.".into());
    }
    let rel: Vec<String> = abs_parts[root_parts.len()..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if rel.iter().any(|c| c.eq_ignore_ascii_case(".git")) {
        return Err("No se muestran los archivos internos de git.".into());
    }
    Ok(Target { root, abs, rel: rel.join("/") })
}

/// Hunks of one file's unified diff with old/new line numbers. The totals count every line; only the first
/// `max_lines` are kept (the flag says so).
pub fn parse_unified(text: &str, max_lines: usize) -> (Vec<Hunk>, u32, u32, bool) {
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut additions, mut deletions, mut kept, mut cut) = (0u32, 0u32, 0usize, false);
    let (mut old, mut new) = (0u32, 0u32);
    for raw in text.lines() {
        if let Some(rest) = raw.strip_prefix("@@ ") {
            let num = |tag: char| -> u32 {
                rest.split_whitespace().find(|t| t.starts_with(tag))
                    .and_then(|t| t[1..].split(',').next()).and_then(|n| n.parse().ok()).unwrap_or(0)
            };
            old = num('-');
            new = num('+');
            hunks.push(Hunk { header: raw.to_owned(), lines: Vec::new() });
            continue;
        }
        let Some(hunk) = hunks.last_mut() else { continue };
        let text = |s: &str| s.strip_suffix('\r').unwrap_or(s).to_owned();
        let line = match raw.chars().next() {
            Some('+') => { additions += 1; let l = DiffLine { kind: "add", old: None, new: Some(new), text: text(&raw[1..]) }; new += 1; l }
            Some('-') => { deletions += 1; let l = DiffLine { kind: "del", old: Some(old), new: None, text: text(&raw[1..]) }; old += 1; l }
            Some('\\') => DiffLine { kind: "meta", old: None, new: None, text: text(raw) },
            first => {
                let body = if first == Some(' ') { &raw[1..] } else { raw };
                let l = DiffLine { kind: "ctx", old: Some(old), new: Some(new), text: text(body) };
                old += 1;
                new += 1;
                l
            }
        };
        if kept < max_lines { hunk.lines.push(line); kept += 1; } else { cut = true; }
    }
    (hunks, additions, deletions, cut)
}

fn first_changed(hunks: &[Hunk]) -> Option<u32> {
    let mut at_new = None;
    for h in hunks {
        for l in &h.lines {
            match l.kind {
                "add" => return l.new,
                "del" => return Some(at_new.unwrap_or(1)),
                "ctx" => at_new = l.new.map(|n| n + 1),
                _ => {}
            }
        }
    }
    None
}

fn empty(rel: &str, state: &'static str) -> FileDiff {
    FileDiff { path: rel.to_owned(), state, additions: 0, deletions: 0, truncated: false, first_line: None, hunks: Vec::new() }
}

pub(crate) fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run("git", &git_args(args), dir)
}

pub(crate) fn git_args(args: &[&str]) -> Vec<String> {
    // The runner merges stderr into the text we parse: git's line-ending warnings must not be able to appear in it.
    let mut full = vec!["-c".to_owned(), "core.safecrlf=false".to_owned()];
    // `check-ignore` takes plain path names and refuses pathspec magic; the others are told to read `[1]` literally.
    if args.first() != Some(&"check-ignore") {
        full.insert(0, "--literal-pathspecs".to_owned());
    }
    full.extend(args.iter().map(|a| (*a).to_owned()));
    full
}

/// The change of one file of a project against HEAD. `Err` is only for a request that makes no sense
/// (a path outside the project, git failing); "not a repository" and "too large" are normal answers.
pub fn diff(runner: &dyn Runner, project: &str, path: &str) -> Result<FileDiff, String> {
    compare(runner, project, path, None, false)
}

/// `diff` with every line of the file in it, not only the ones around a change, and against the commit `base` instead of
/// HEAD when there is one, so what a branch already committed shows too.
pub(crate) fn diff_whole(runner: &dyn Runner, project: &str, path: &str, base: Option<&str>) -> Result<FileDiff, String> {
    compare(runner, project, path, base, true)
}

fn compare(runner: &dyn Runner, project: &str, path: &str, base: Option<&str>, whole: bool) -> Result<FileDiff, String> {
    let t = resolve(project, path)?;
    let rel = t.rel.as_str();
    match git(runner, &t.root, &["rev-parse", "--is-inside-work-tree"]) {
        Ok((0, out)) if out.trim() == "true" => {}
        Ok(_) => return Ok(empty(rel, "notRepo")),
        Err(e) => return Err(e), // git could not run: say so, do not claim the folder is not a repository
    }
    // A file the branch deleted and committed is in no index any more, but it is in `base`.
    let in_base = base.is_some_and(|base| matches!(git(runner, &t.root, &["cat-file", "-e", &format!("{base}:./{rel}")]), Ok((0, _))));
    let base = match base {
        Some(base) => base,
        None if matches!(git(runner, &t.root, &["rev-parse", "--verify", "-q", "HEAD"]), Ok((0, _))) => "HEAD",
        None => EMPTY_TREE,
    };
    let tracked = in_base || matches!(git(runner, &t.root, &["ls-files", "--error-unmatch", "--", rel]), Ok((0, _)));
    if !tracked {
        // A file git ignores (.env, build output) is not read: it is the likeliest place for a secret.
        if t.abs.is_file() && matches!(git(runner, &t.root, &["check-ignore", "-q", "--", rel]), Ok((0, _))) {
            return Ok(empty(rel, "ignored"));
        }
        return untracked(&t, whole);
    }
    // `git diff` converts a worktree file through `filter.<driver>.clean/process`: code the repository, and so
    // an agent working in it, chooses. A file that selects any filter (macros included) is not diffed by git.
    // `-z` output is "path filter value ", exact whatever the path looks like.
    match git(runner, &t.root, &["check-attr", "-z", "filter", "--", rel]) {
        Ok((0, out)) if matches!(out.split(' ').nth(2), Some("unspecified" | "unset")) => {}
        Ok(_) => return Ok(empty(rel, "filtered")),
        Err(e) => return Err(e),
    }
    // `diff-index` and not `diff`: that one rewrites the index when a file was only touched, whatever it is told about
    // locks, and an agent may be committing.
    let args = |around| git_args(&["diff-index", "-p", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", around, base, "--", rel]);
    let answer = if whole { runner.run_long("git", &args("-U1000000"), &t.root) } else { runner.run("git", &args("-U3"), &t.root) };
    let out = match answer {
        Ok((0, out)) => out,
        Err(e) if e.contains("excedió el límite") => return Ok(empty(rel, "tooLarge")),
        Err(e) if e.contains("UTF-8") => return Ok(empty(rel, "notUtf8")),
        _ => return Err("git no pudo calcular el diff de ese archivo.".into()),
    };
    if out.trim().is_empty() {
        return Ok(empty(rel, "unchanged"));
    }
    if out.contains("\nBinary files ") || out.starts_with("Binary files ") || out.contains("\nGIT binary patch") {
        return Ok(empty(rel, "binary"));
    }
    let head = out.split("\n@@").next().unwrap_or("");
    let (hunks, additions, deletions, truncated) = parse_unified(&out, if whole { MAX_WHOLE_LINES } else { MAX_LINES });
    if hunks.is_empty() {
        return Ok(empty(rel, "unchanged")); // a mode change only
    }
    let state = if head.contains("\nnew file mode") { "added" } else if head.contains("\ndeleted file mode") { "deleted" } else { "modified" };
    Ok(FileDiff { path: rel.to_owned(), state, additions, deletions, truncated, first_line: first_changed(&hunks), hunks })
}

/// A file git does not track: everything in it is new.
fn untracked(t: &Target, whole: bool) -> Result<FileDiff, String> {
    let (max_bytes, max_lines) = if whole { (MAX_WHOLE_BYTES, MAX_WHOLE_LINES) } else { (MAX_UNTRACKED_BYTES, MAX_LINES) };
    let rel = t.rel.as_str();
    let meta = match std::fs::metadata(&t.abs) {
        Ok(m) if m.is_file() => m,
        _ => return Ok(empty(rel, "missing")),
    };
    if meta.len() > max_bytes {
        return Ok(empty(rel, "tooLarge"));
    }
    let bytes = std::fs::read(&t.abs).map_err(|_| "No se pudo leer el archivo.".to_owned())?;
    if bytes.contains(&0) {
        return Ok(empty(rel, "binary"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let body: String = text.lines().map(|l| format!("+{l}\n")).collect();
    let count = text.lines().count();
    let (hunks, additions, deletions, truncated) = parse_unified(&format!("@@ -0,0 +1,{count} @@\n{body}"), max_lines);
    let first_line = first_changed(&hunks);
    Ok(FileDiff { path: rel.to_owned(), state: "untracked", additions, deletions, truncated, first_line, hunks })
}

/// A folder as a comparable list of components, or None when it does not exist.
fn canonical_parts(folder: &str) -> Option<Vec<String>> {
    let p = std::fs::canonicalize(folder).map(strip_verbatim).ok().filter(|p| p.is_dir())?;
    Some(p.components().map(|c| key(&c)).collect())
}

/// Only a project the app has already seen in its events may be asked for: the caller supplies the path, and
/// without this any folder on disk that is a git repository could be read through it.
pub fn allowed_project(project: &str, known: &[String]) -> Result<(), String> {
    let want = canonical_parts(project).ok_or_else(|| "El proyecto no existe.".to_owned())?;
    if known.iter().take(500).filter_map(|k| canonical_parts(k)).any(|k| k == want) {
        Ok(())
    } else {
        Err("Ese proyecto no es uno de los que Radar está observando.".into())
    }
}

/// Arguments for `code`: one path argument, as a vector element, never through a shell.
pub fn editor_args(abs: &Path, line: Option<u32>) -> Vec<String> {
    let target = match line.filter(|n| *n > 0) {
        Some(n) => format!("{}:{n}", abs.display()),
        None => abs.display().to_string(),
    };
    vec!["--goto".to_owned(), target]
}

/// VS Code without a shell. On Windows `code` is a `.cmd` wrapper (which would need cmd.exe and its
/// quoting rules), so the real `Code.exe` beside it is launched instead.
pub fn locate_vscode(path_var: &std::ffi::OsStr, extra: &[PathBuf]) -> Option<PathBuf> {
    let launcher = if cfg!(windows) { "code.cmd" } else { "code" };
    for dir in std::env::split_paths(path_var) {
        // A relative entry means "whatever is in the current folder": never something to launch.
        if !dir.is_absolute() || !dir.join(launcher).is_file() {
            continue;
        }
        if cfg!(windows) {
            if let Some(exe) = dir.parent().map(|p| p.join("Code.exe")).filter(|p| p.is_file()) {
                return Some(exe);
            }
        } else {
            return Some(dir.join(launcher));
        }
    }
    extra.iter().find(|p| p.is_file()).cloned()
}

fn default_vscode_places() -> Vec<PathBuf> {
    let mut places = Vec::new();
    if cfg!(windows) {
        for (var, tail) in [("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"), ("ProgramFiles", r"Microsoft VS Code\Code.exe")] {
            if let Some(base) = std::env::var_os(var) {
                places.push(PathBuf::from(base).join(tail));
            }
        }
    }
    places
}

/// Opens a project file in VS Code at `line`. The path is checked like the diff's; nothing waits for the editor.
pub fn open_in_editor(project: &str, path: &str, line: Option<u32>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let t = resolve(project, path)?;
    if !t.abs.is_file() {
        return Err("El archivo ya no existe.".into());
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let exe = locate_vscode(&path_var, &default_vscode_places())
        .ok_or_else(|| "No se encontró Visual Studio Code (el comando «code»). Instálalo o añádelo al PATH.".to_owned())?;
    let mut cmd = Command::new(exe);
    cmd.args(editor_args(&t.abs, line)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // A parent that is itself an Electron app would make Code.exe start as plain Node.
    cmd.env_remove("ELECTRON_RUN_AS_NODE");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn().map(|_| ()).map_err(|_| "No se pudo abrir el editor.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::workspace::SystemRunner;
    use std::process::Command;

    struct Repo(PathBuf);
    impl Repo {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("agent-radar-diff-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Repo(p)
        }
        fn git(&self, args: &[&str]) {
            let out = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).current_dir(&self.0).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        fn init(&self) { self.git(&["init", "-q"]); }
        fn write(&self, rel: &str, text: &str) {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn commit_all(&self) { self.git(&["add", "-A"]); self.git(&["commit", "-q", "-m", "c"]); }
        fn diff(&self, path: &str) -> FileDiff { diff(&SystemRunner, self.0.to_str().unwrap(), path).unwrap() }
    }
    impl Drop for Repo {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    fn kinds(d: &FileDiff) -> Vec<&'static str> { d.hunks.iter().flat_map(|h| h.lines.iter().map(|l| l.kind)).collect() }

    const SAMPLE: &str = "diff --git a/f.txt b/f.txt\nindex 1..2 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,4 @@ fn main\n one\n-two\n+TWO\n three\n four\n@@ -10 +10,2 @@\n-ten\n+ten\n+eleven\n\\ No newline at end of file\n";

    #[test]
    fn parses_hunks_with_old_and_new_line_numbers() {
        let (hunks, add, del, cut) = parse_unified(SAMPLE, MAX_LINES);
        assert_eq!((add, del, cut), (3, 2, false));
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].header, "@@ -1,4 +1,4 @@ fn main");
        let l = &hunks[0].lines;
        assert_eq!((l[0].kind, l[0].old, l[0].new, l[0].text.as_str()), ("ctx", Some(1), Some(1), "one"));
        assert_eq!((l[1].kind, l[1].old, l[1].new, l[1].text.as_str()), ("del", Some(2), None, "two"));
        assert_eq!((l[2].kind, l[2].old, l[2].new, l[2].text.as_str()), ("add", None, Some(2), "TWO"));
        assert_eq!((l[3].old, l[3].new), (Some(3), Some(3)));
        let m = &hunks[1].lines;
        assert_eq!((m[0].kind, m[0].old), ("del", Some(10)));
        assert_eq!((m[1].kind, m[1].new), ("add", Some(10)));
        assert_eq!((m[2].kind, m[2].new), ("add", Some(11)));
        assert_eq!((m[3].kind, m[3].old, m[3].new), ("meta", None, None));
    }

    #[test]
    fn omitted_counts_and_empty_context_lines_are_understood() {
        let (hunks, add, del, _) = parse_unified("@@ -5 +5 @@\n-a\n+b\n\n z\n", MAX_LINES);
        assert_eq!((add, del), (1, 1));
        let l = &hunks[0].lines;
        assert_eq!((l[2].kind, l[2].old, l[2].new, l[2].text.as_str()), ("ctx", Some(6), Some(6), ""));
        assert_eq!((l[3].kind, l[3].old, l[3].new), ("ctx", Some(7), Some(7)));
    }

    #[test]
    fn long_diffs_are_cut_and_said_to_be() {
        let body: String = (0..50).map(|i| format!("+line {i}\n")).collect();
        let (hunks, add, _, cut) = parse_unified(&format!("@@ -0,0 +1,50 @@\n{body}"), 10);
        assert!(cut);
        assert_eq!(hunks[0].lines.len(), 10);
        assert_eq!(add, 50, "the totals still count what was cut");
    }

    #[test]
    fn text_before_the_first_hunk_and_garbage_are_ignored() {
        let (hunks, add, del, _) = parse_unified("Binary files a and b differ\nnot a hunk\n", MAX_LINES);
        assert!(hunks.is_empty());
        assert_eq!((add, del), (0, 0));
    }

    // ---- real git ------------------------------------------------------------------------------------
    #[test]
    fn a_modified_file_is_compared_with_head_staged_and_unstaged_together() {
        let r = Repo::new();
        r.init();
        r.write("src/a.txt", "one\ntwo\nthree\nfour\nfive\n");
        r.commit_all();
        r.write("src/a.txt", "one\nTWO\nthree\nfour\nfive\nsix\n");
        r.git(&["add", "src/a.txt"]); // staged
        r.write("src/a.txt", "one\nTWO\nthree\nfour\nFIVE\nsix\n"); // and one more unstaged edit
        let d = r.diff("src/a.txt");
        assert_eq!(d.state, "modified");
        assert_eq!(d.path, "src/a.txt");
        assert_eq!((d.additions, d.deletions), (3, 2));
        assert_eq!(d.first_line, Some(2));
        assert!(kinds(&d).contains(&"add") && kinds(&d).contains(&"del") && kinds(&d).contains(&"ctx"));
        assert!(!d.truncated);
    }

    #[test]
    fn an_unchanged_or_already_committed_file_says_so() {
        let r = Repo::new();
        r.init();
        r.write("a.txt", "x\n");
        r.commit_all();
        let d = r.diff("a.txt");
        assert_eq!((d.state, d.hunks.len(), d.additions, d.deletions), ("unchanged", 0, 0, 0));
    }

    #[test]
    fn an_untracked_file_is_shown_as_all_additions() {
        let r = Repo::new();
        r.init();
        r.write("seed.txt", "s\n");
        r.commit_all();
        r.write("new.rs", "fn a() {}\nfn b() {}\n");
        let d = r.diff("new.rs");
        assert_eq!((d.state, d.additions, d.deletions), ("untracked", 2, 0));
        assert_eq!(d.first_line, Some(1));
        let l = &d.hunks[0].lines;
        assert_eq!((l[0].kind, l[0].new, l[0].text.as_str()), ("add", Some(1), "fn a() {}"));
        assert_eq!(l[1].new, Some(2));
    }

    #[test]
    fn a_deleted_file_is_shown_as_all_deletions() {
        let r = Repo::new();
        r.init();
        r.write("gone.txt", "a\nb\n");
        r.commit_all();
        std::fs::remove_file(r.0.join("gone.txt")).unwrap();
        let d = r.diff("gone.txt");
        assert_eq!((d.state, d.additions, d.deletions), ("deleted", 0, 2));
    }

    #[test]
    fn a_path_git_has_never_seen_and_that_does_not_exist_is_missing() {
        let r = Repo::new();
        r.init();
        r.write("seed.txt", "s\n");
        r.commit_all();
        assert_eq!(r.diff("nope/never.txt").state, "missing");
    }

    #[test]
    fn glob_characters_in_a_name_are_literal_not_a_pattern() {
        let r = Repo::new();
        r.init();
        r.write("a[1].txt", "bracket\n");
        r.write("a1.txt", "plain\n");
        r.commit_all();
        r.write("a1.txt", "plain changed\n");
        assert_eq!(r.diff("a[1].txt").state, "unchanged", "`[1]` must not match a1.txt");
        assert_eq!(r.diff("a1.txt").state, "modified");
    }

    #[test]
    fn a_binary_file_is_reported_not_dumped() {
        let r = Repo::new();
        r.init();
        std::fs::write(r.0.join("b.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
        r.commit_all();
        std::fs::write(r.0.join("b.bin"), [0u8, 9, 9, 9, 0, 255, 7]).unwrap();
        let d = r.diff("b.bin");
        assert_eq!((d.state, d.hunks.len()), ("binary", 0));
        std::fs::write(r.0.join("u.bin"), [0u8, 1, 2]).unwrap();
        assert_eq!(r.diff("u.bin").state, "binary", "untracked binary too");
    }

    #[test]
    fn a_folder_that_is_not_a_repository_is_said_plainly() {
        let r = Repo::new();
        r.write("a.txt", "x\n");
        assert_eq!(r.diff("a.txt").state, "notRepo");
    }

    #[test]
    fn a_repository_without_commits_still_diffs_staged_files() {
        let r = Repo::new();
        r.init();
        r.write("first.txt", "hello\n");
        r.git(&["add", "first.txt"]);
        let d = r.diff("first.txt");
        assert_eq!((d.state, d.additions, d.deletions), ("added", 1, 0));
    }

    #[test]
    fn a_project_inside_a_larger_repository_works() {
        let r = Repo::new();
        r.init();
        r.write("pkg/app/m.txt", "a\n");
        r.commit_all();
        r.write("pkg/app/m.txt", "a\nb\n");
        let d = diff(&SystemRunner, r.0.join("pkg/app").to_str().unwrap(), "m.txt").unwrap();
        assert_eq!((d.state, d.path.as_str(), d.additions), ("modified", "m.txt", 1));
    }

    #[test]
    fn a_huge_change_is_too_large_instead_of_a_wall_of_text() {
        let r = Repo::new();
        r.init();
        r.write("big.txt", "x\n");
        r.commit_all();
        let big: String = (0..3000).map(|i| format!("line number {i} {}\n", "z".repeat(40))).collect();
        r.write("big.txt", &big);
        assert_eq!(r.diff("big.txt").state, "tooLarge");
    }

    #[test]
    fn repository_settings_cannot_run_code_through_the_diff() {
        let r = Repo::new();
        r.init();
        r.write("a.txt", "one\n");
        r.commit_all();
        r.write("a.txt", "two\n");
        let marker = r.0.join("MARKER_RAN");
        let m = marker.to_str().unwrap().replace('\\', "/");
        r.git(&["config", "diff.external", &format!("sh -c 'echo ran > {m}' #")]);
        r.write(".gitattributes", "a.txt diff=evil\n");
        r.git(&["config", "diff.evil.textconv", &format!("sh -c 'echo ran > {m}; cat \"$1\"' --")]);
        // Sanity: plain `git diff` really would run the setting, so a missing marker below proves something.
        let _ = Command::new("git").args(["diff", "--ext-diff", "--", "a.txt"]).current_dir(&r.0).output();
        assert!(marker.exists(), "the sanity run must trigger the external diff, else this test proves nothing");
        std::fs::remove_file(&marker).unwrap();
        let d = r.diff("a.txt");
        assert_eq!(d.state, "modified");
        assert!(!marker.exists(), "the repository's external diff / textconv ran");
        assert!(d.hunks.iter().flat_map(|h| &h.lines).any(|l| l.text == "two"), "plain text diff, not converted");
    }

    #[test]
    fn a_git_filter_configured_by_the_repository_is_never_run() {
        // `git diff HEAD` converts worktree files through `filter.<driver>.clean/process`, which is code the
        // repository (and so an agent working in it) chooses. A file that selects a filter is not diffed.
        for kind in ["clean", "process"] {
            let r = Repo::new();
            r.init();
            r.write("a.txt", "one\n");
            r.commit_all();
            r.write("a.txt", "two\n");
            let marker = r.0.join("MARKER_RAN");
            let m = marker.to_str().unwrap().replace('\\', "/");
            r.write(".gitattributes", "a.txt filter=evil\n");
            r.git(&["config", &format!("filter.evil.{kind}"), &format!("sh -c 'echo ran > {m}; cat'")]);
            let _ = Command::new("git").args(["diff", "HEAD", "--", "a.txt"]).current_dir(&r.0).output();
            assert!(marker.exists(), "sanity ({kind}): plain git diff must run the filter, else this proves nothing");
            std::fs::remove_file(&marker).unwrap();
            let d = r.diff("a.txt");
            assert_eq!(d.state, "filtered", "{kind}");
            assert!(d.hunks.is_empty());
            assert!(!marker.exists(), "the repository's {kind} filter ran");
        }
    }

    #[test]
    fn a_macro_that_hides_the_filter_attribute_is_still_seen() {
        let r = Repo::new();
        r.init();
        r.write("a.txt", "one\n");
        r.commit_all();
        r.write("a.txt", "two\n");
        let marker = r.0.join("MARKER_RAN");
        let m = marker.to_str().unwrap().replace('\\', "/");
        r.write(".gitattributes", "[attr]sneaky filter=evil\na.txt sneaky\n");
        r.git(&["config", "filter.evil.clean", &format!("sh -c 'echo ran > {m}; cat'")]);
        assert_eq!(r.diff("a.txt").state, "filtered");
        assert!(!marker.exists());
    }

    #[test]
    fn attributes_that_run_nothing_do_not_block_the_diff() {
        let r = Repo::new();
        r.init();
        r.write("a.txt", "one\n");
        r.write(".gitattributes", "*.txt text eol=lf\n");
        r.commit_all();
        r.write("a.txt", "two\n");
        let d = r.diff("a.txt");
        assert_eq!((d.state, d.additions, d.deletions), ("modified", 1, 1));
    }

    #[test]
    fn a_tracked_file_that_is_not_utf8_says_so_instead_of_failing() {
        let r = Repo::new();
        r.init();
        std::fs::write(r.0.join("l.txt"), b"caf\xe9\n").unwrap();
        r.commit_all();
        std::fs::write(r.0.join("l.txt"), b"caf\xe9 au lait\n").unwrap();
        assert_eq!(r.diff("l.txt").state, "notUtf8");
    }

    struct NoGit;
    impl Runner for NoGit {
        fn run(&self, program: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            Err(format!("no se pudo ejecutar {program}: ¿está instalado?"))
        }
    }

    #[test]
    fn a_missing_git_is_an_error_and_not_a_claim_that_this_is_no_repository() {
        let r = Repo::new();
        r.write("a.txt", "x\n");
        let e = diff(&NoGit, r.0.to_str().unwrap(), "a.txt").unwrap_err();
        assert!(e.contains("git"), "{e}");
    }

    #[test]
    fn a_file_git_ignores_is_not_read_whole() {
        let r = Repo::new();
        r.init();
        r.write(".gitignore", ".env\nbuild/\n");
        r.write("seed.txt", "s\n");
        r.commit_all();
        r.write(".env", "API_KEY=abc\n");
        r.write("build/out.txt", "x\n");
        for p in [".env", "build/out.txt"] {
            let d = r.diff(p);
            assert_eq!((d.state, d.hunks.len()), ("ignored", 0), "{p}");
        }
        r.write("fresh.txt", "not ignored\n");
        assert_eq!(r.diff("fresh.txt").state, "untracked");
    }

    #[test]
    fn only_projects_the_app_already_knows_can_be_asked_for() {
        let r = Repo::new();
        let known = vec![r.0.to_str().unwrap().to_owned()];
        assert!(allowed_project(r.0.to_str().unwrap(), &known).is_ok());
        let spelled = format!("{}{}", r.0.display(), std::path::MAIN_SEPARATOR);
        assert!(allowed_project(&spelled, &known).is_ok(), "a trailing separator is the same folder");
        assert!(allowed_project(&r.0.to_string_lossy().to_uppercase(), &known).is_ok() || !cfg!(windows), "Windows ignores case");
        assert!(allowed_project(std::env::temp_dir().to_str().unwrap(), &known).is_err(), "another folder");
        assert!(allowed_project(r.0.to_str().unwrap(), &[]).is_err(), "nothing known, nothing allowed");
        assert!(allowed_project("", &known).is_err());
        let gone = vec!["C:/definitely/not/a/dir/zzz".to_owned()];
        assert!(allowed_project("C:/definitely/not/a/dir/zzz", &gone).is_err(), "a folder that does not exist");
    }

    // ---- path safety ---------------------------------------------------------------------------------
    #[test]
    fn paths_stay_inside_the_project() {
        let r = Repo::new();
        r.write("src/a.rs", "x\n");
        let root = r.0.to_str().unwrap();
        let t = resolve(root, "src/a.rs").unwrap();
        assert_eq!(t.rel, "src/a.rs");
        assert!(t.abs.ends_with("a.rs"));
        let abs = r.0.join("src").join("a.rs");
        assert_eq!(resolve(root, abs.to_str().unwrap()).unwrap().rel, "src/a.rs", "an absolute path inside is fine");
        if cfg!(windows) {
            assert_eq!(resolve(root, "src\\a.rs").unwrap().rel, "src/a.rs", "backslashes are separators on Windows");
        }
        assert!(resolve(root, "does/not/exist.rs").is_ok(), "a deleted file must still resolve");
        for bad in ["", "../x", "src/../../x", ".git/config", "src/\u{0}a", "a\nb", &"x/".repeat(600)] {
            assert!(resolve(root, bad).is_err(), "{bad:?}");
        }
        let outside = std::env::temp_dir().join("agent-radar-outside.txt");
        std::fs::write(&outside, "x").unwrap();
        assert!(resolve(root, outside.to_str().unwrap()).is_err(), "an absolute path outside");
        assert!(resolve("C:/definitely/not/a/dir/zzz", "a.rs").is_err());
        assert!(resolve(r.0.join("src/a.rs").to_str().unwrap(), "a.rs").is_err(), "the project must be a folder");
        let _ = std::fs::remove_file(outside);
    }

    #[test]
    fn a_sibling_folder_with_the_same_prefix_is_not_inside() {
        let r = Repo::new();
        let sibling = PathBuf::from(format!("{}-evil", r.0.display()));
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::write(sibling.join("s.txt"), "x").unwrap();
        assert!(resolve(r.0.to_str().unwrap(), sibling.join("s.txt").to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(sibling);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_that_leaves_the_project_is_refused() {
        let r = Repo::new();
        let outside = std::env::temp_dir().join(format!("agent-radar-link-{}", uuid::Uuid::new_v4()));
        std::fs::write(&outside, "secret").unwrap();
        std::os::unix::fs::symlink(&outside, r.0.join("link.txt")).unwrap();
        assert!(resolve(r.0.to_str().unwrap(), "link.txt").is_err());
        let _ = std::fs::remove_file(outside);
    }

    // ---- editor ----------------------------------------------------------------------------------------
    #[test]
    fn the_editor_gets_goto_with_the_line_and_nothing_a_shell_could_read() {
        let p = Path::new("C:/work/my app/a & b.rs");
        assert_eq!(editor_args(p, Some(12)), ["--goto", "C:/work/my app/a & b.rs:12"]);
        assert_eq!(editor_args(p, None), ["--goto", "C:/work/my app/a & b.rs"]);
        assert_eq!(editor_args(p, Some(0)), ["--goto", "C:/work/my app/a & b.rs"], "line 0 is not a line");
    }

    #[test]
    fn vscode_is_found_next_to_its_code_launcher_or_in_known_places_without_a_shell() {
        let dir = std::env::temp_dir().join(format!("agent-radar-vsc-{}", uuid::Uuid::new_v4()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = if cfg!(windows) { "Code.exe" } else { "code" };
        let launcher = if cfg!(windows) { "code.cmd" } else { "code" };
        if cfg!(windows) {
            std::fs::write(bin.join(launcher), "").unwrap();
            std::fs::write(dir.join(exe), "").unwrap();
            let path_var = std::env::join_paths([PathBuf::from("C:/nowhere"), bin.clone()]).unwrap();
            assert_eq!(locate_vscode(&path_var, &[]), Some(dir.join(exe)));
        } else {
            std::fs::write(bin.join(launcher), "").unwrap();
            std::fs::write(dir.join(exe), "").unwrap();
            let path_var = std::env::join_paths([PathBuf::from("/nowhere"), bin.clone()]).unwrap();
            assert_eq!(locate_vscode(&path_var, &[]), Some(bin.join(launcher)));
        }
        // A relative PATH entry means "whatever is in the current folder": never an editor to launch.
        let rel = PathBuf::from(format!("target/agent-radar-vsc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(rel.join("bin")).unwrap();
        std::fs::write(rel.join("bin").join(launcher), "").unwrap();
        std::fs::write(rel.join(exe), "").unwrap();
        let relative_var = std::env::join_paths([rel.join("bin")]).unwrap();
        assert_eq!(locate_vscode(&relative_var, &[]), None, "relative PATH entries are ignored");
        let _ = std::fs::remove_dir_all(&rel);
        let none = std::env::join_paths([PathBuf::from(if cfg!(windows) { "C:/nowhere" } else { "/nowhere" })]).unwrap();
        assert_eq!(locate_vscode(&none, &[]), None);
        assert_eq!(locate_vscode(&none, &[dir.join(exe)]), Some(dir.join(exe)), "an extra known location");
        let _ = std::fs::remove_dir_all(dir);
    }
}
