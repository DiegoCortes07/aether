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
    for object in objects {
        let kind = git(runner, dir, &["cat-file", "-t", object], &mut budget)?;
        match kind.trim() {
            "tree" => {},
            "commit" | "blob" => {
                let content = git(runner, dir, &["cat-file", "-p", object], &mut budget)?;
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
    Ok((head.to_owned(), branch.to_owned()))
}
