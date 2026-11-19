//! Bounded, fail-closed inspection of the exact history sent by the initial push.
use std::path::Path;
use super::workspace::Runner;
use crate::assistant::policy::{content_danger, Danger};

const ERROR: &str = "no se pudo comprobar de forma segura todo el historial; no se subió nada";
const SECRET: &str = "el historial contiene posibles credenciales o rutas sensibles; no se subió nada";
const MAX_OBJECTS: usize = 512;
const MAX_COMMITS: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;

fn git(runner: &dyn Runner, dir: &Path, args: &[&str], budget: &mut usize) -> Result<String, String> {
    let args = args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let (code, out) = runner.run("git", &args, dir).map_err(|_| ERROR.to_owned())?;
    if code != 0 || out.len() > 64 * 1024 { return Err(ERROR.into()); }
    *budget = budget.checked_add(out.len()).ok_or(ERROR)?;
    if *budget > MAX_BYTES { return Err(ERROR.into()); }
    Ok(out)
}
fn oid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn sensitive(path: &str) -> bool {
    path.split('/').any(|p| {
        let p = p.to_ascii_lowercase();
        p == ".env" || p.starts_with(".env.") || [".ssh", ".aws", ".gnupg", ".kube", ".azure", ".docker", ".npmrc", ".netrc", ".pypirc", "credentials.json", "auth.json", "id_rsa", "id_ed25519"].contains(&p.as_str())
            || [".pem", ".p12", ".pfx", ".key", ".keystore"].iter().any(|suffix| p.ends_with(suffix))
    })
}

pub(super) fn inspect(runner: &dyn Runner, dir: &Path) -> Result<(String, String), String> {
    let mut budget = 0;
    let head = git(runner, dir, &["rev-parse", "--verify", "HEAD^{commit}"], &mut budget)?;
    let head = head.trim();
    if !oid(head) { return Err(ERROR.into()); }
    let shallow = git(runner, dir, &["rev-parse", "--is-shallow-repository"], &mut budget)?;
    if shallow.trim() != "false" { return Err(ERROR.into()); }
    let branch = git(runner, dir, &["symbolic-ref", "--quiet", "--short", "HEAD"], &mut budget)?;
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') || branch.chars().any(|c| c.is_control() || c.is_whitespace() || c == ':') { return Err(ERROR.into()); }
    let commits = git(runner, dir, &["rev-list", "--max-count=257", head], &mut budget)?;
    let commits: Vec<_> = commits.lines().collect();
    if commits.is_empty() || commits.len() > MAX_COMMITS || commits.iter().any(|v| !oid(v)) || commits[0] != head { return Err(ERROR.into()); }
    for commit in &commits {
        let tree = git(runner, dir, &["ls-tree", "-r", "-z", "--full-tree", commit], &mut budget)?;
        if !tree.is_empty() && !tree.ends_with('\0') { return Err(ERROR.into()); }
        for entry in tree.split_terminator('\0') {
            let (header, path) = entry.split_once('\t').ok_or(ERROR)?;
            let parts: Vec<_> = header.split(' ').collect();
            if parts.len() != 3 || parts[1] != "blob" || !oid(parts[2]) || path.is_empty() { return Err(ERROR.into()); }
            if sensitive(path) { return Err(SECRET.into()); }
        }
    }
    let objects = git(runner, dir, &["rev-list", "--objects", "--no-object-names", head], &mut budget)?;
    let objects: Vec<_> = objects.lines().collect();
    if objects.is_empty() || objects.len() > MAX_OBJECTS || objects.iter().any(|v| !oid(v)) { return Err(ERROR.into()); }
    check_objects(runner, dir, &objects, &mut budget)?;
    Ok((head.to_owned(), branch.to_owned()))
}

/// Every commit message and blob among `objects` is free of credentials (trees carry only names, checked apart).
fn check_objects(runner: &dyn Runner, dir: &Path, objects: &[&str], budget: &mut usize) -> Result<(), String> {
    for object in objects {
        let kind = git(runner, dir, &["cat-file", "-t", object], budget)?;
        match kind.trim() {
            "tree" => {},
            "commit" | "blob" => {
                let content = git(runner, dir, &["cat-file", "-p", object], budget)?;
                // Tree/parent object IDs are not credentials; the policy deliberately masks hashes.
                let checked = if kind.trim() == "commit" {
                    let (headers, message) = content.split_once("\n\n").ok_or(ERROR)?;
                    format!("{}\n\n{}", headers.lines().filter(|line| !line.starts_with("tree ") && !line.starts_with("parent ")).collect::<Vec<_>>().join("\n"), message)
                } else { content };
                if matches!(content_danger(&checked), Danger::Deny(_)) { return Err(SECRET.into()); }
            }
            _ => return Err(ERROR.into()),
        }
    }
    Ok(())
}

const OUTGOING_ERROR: &str = "no pude revisar de forma segura los commits que saldrían (demasiados o ilegibles); no subí nada: súbelos desde tu terminal";
const OUTGOING_SECRET: &str = "los commits que saldrían contienen posibles credenciales o rutas sensibles; no subí nada";

/// Known credential formats as one extended regex for `git log -G/--grep`: the token prefixes `redact` masks (at the
/// start of a token, as long as `redact` requires) plus a few more token formats, private-key PEM and PGP headers, and
/// URLs that carry a password. Built at run time, so this source file never carries a line the scan would flag.
fn secret_pattern() -> String {
    const MORE_PREFIXES: [(&str, usize); 3] = [("npm_", 36), ("GOCSPX-", 28), ("glsa_", 32)];
    let mut parts: Vec<String> = crate::assistant::SECRET_PREFIXES.iter().chain(MORE_PREFIXES.iter())
        .map(|(prefix, min)| format!("(^|[^A-Za-z0-9_-]){prefix}[A-Za-z0-9_-]{{{}}}", min.saturating_sub(prefix.len()).max(1)))
        .collect();
    parts.push(format!("-----BEGIN [A-Z ]*{} KEY( BLOCK)?-----", "PRIVATE"));
    // scheme://user:password@host, not a template (`{}`, `$VAR`, `<pass>`).
    parts.push("[A-Za-z][A-Za-z0-9+.-]*://[^/ :@{}$<>]+:[^/ @{}$<>]{3,}@".to_owned());
    parts.join("|")
}

/// What a push of `tips` would send to a remote whose branches point at `known` (odd/tasks/aether-self-sufficient.md
/// S3): the commits reachable from the tips and from none of `known` (ids this clone lacks are ignored, so an empty or
/// unknown remote means the whole history). Checked in four bounded git processes, fail closed: at most 256 commits
/// leave; none adds or changes a sensitive path (.env, keys, credential files); no added or removed line and no commit
/// message carries a known credential format. Unlike the first push, whole blobs are not scanned with `redact`'s
/// hash-shaped heuristic: source code is full of hashes and `token: String`, and the remote already holds the rest of
/// the history. Returns how many commits leave.
pub(super) fn inspect_outgoing(runner: &dyn Runner, dir: &Path, tips: &[String], known: &[String]) -> Result<usize, String> {
    let outgoing = |_: String| OUTGOING_ERROR.to_owned();
    let mut budget = 0;
    if tips.is_empty() || tips.iter().chain(known).any(|t| !oid(t)) { return Err(OUTGOING_ERROR.into()); }
    let shallow = git(runner, dir, &["rev-parse", "--is-shallow-repository"], &mut budget).map_err(outgoing)?;
    if shallow.trim() != "false" { return Err(OUTGOING_ERROR.into()); }
    let mut run = |head: &[&str]| -> Result<String, String> {
        let mut args: Vec<&str> = head.iter().copied().chain(["--ignore-missing"]).chain(tips.iter().map(String::as_str)).collect();
        if !known.is_empty() { args.push("--not"); args.extend(known.iter().map(String::as_str)); }
        git(runner, dir, &args, &mut budget).map_err(outgoing)
    };
    let commits = run(&["rev-list", "--max-count=257"])?;
    let commits: Vec<&str> = commits.lines().filter(|l| !l.is_empty()).collect();
    if commits.len() > MAX_COMMITS || commits.iter().any(|c| !oid(c)) { return Err(OUTGOING_ERROR.into()); }
    if commits.is_empty() { return Ok(0); }
    // -m: a merge lists its paths against each parent; deleted paths carry no content and are not checked.
    let paths = run(&["-c", "core.quotepath=false", "log", "--format=", "--name-only", "-z", "-m", "--no-renames", "--diff-filter=d"])?;
    if paths.split(['\0', '\n']).any(|p| !p.is_empty() && sensitive(p)) { return Err(OUTGOING_SECRET.into()); }
    let pattern = secret_pattern();
    let lines = format!("-G{pattern}");
    let hits = run(&["log", "--format=%H", "--text", "-m", "--no-ext-diff", "--no-textconv", &lines])?;
    if hits.lines().any(|l| oid(l.trim())) { return Err(OUTGOING_SECRET.into()); }
    let message = format!("--grep={pattern}");
    let hits = run(&["log", "--format=%H", "-E", &message])?;
    if hits.lines().any(|l| oid(l.trim())) { return Err(OUTGOING_SECRET.into()); }
    Ok(commits.len())
}
