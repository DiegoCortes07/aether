//! Creates an explicitly approved, unreferenced local commit for working-tree changes.
use super::{private, source::Checkout, store::{self, Store}};
use aether_run::bundle::{self, eligible_blob, MAX_BYTES, MAX_FILE_BYTES, MAX_FILES};
use aether_run::sha256;
use crate::aether::project_state::adapter::file_identity;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

const INVALID: &str = "no pude verificar una instantánea privada segura; no se ha cambiado tu rama ni tu índice";
const UNSTABLE: &str = "unstable_tree: los archivos, el índice o HEAD cambiaron durante la comprobación; vuelve a revisar la lista";
const USAGE: &str = "usa /equipos instantanea para revisar todos los cambios, o /equipos instantanea crear <huella> para confirmar esa lista";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    path: String,
    deleted: bool,
}

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Clone))]
struct Blob {
    path: String,
    mode: u32,
    bytes: Option<Vec<u8>>,
}

#[derive(Serialize)]
struct FingerprintFile<'a> {
    path: &'a str,
    mode: u32,
    len: usize,
    sha256: String,
    deleted: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct View {
    project: String,
    worktree: PathBuf,
    head: String,
    files: Vec<Blob>,
    digest: String,
    bytes: u64,
}

/// `args` begins after `/equipos instantanea`; preview is read-only, creation requires the exact preview digest.
pub(super) fn command(db: &Store, repo: &Checkout<'_>, project: &str, args: &str) -> Result<String, String> {
    db.writable()?;
    match args.split_whitespace().collect::<Vec<_>>().as_slice() {
        [] => preview(db, repo, project),
        ["crear", digest] if lower_hex(digest, 64) => create(db, repo, project, digest),
        _ => Err(USAGE.into()),
    }
}

fn preview(db: &Store, repo: &Checkout<'_>, project: &str) -> Result<String, String> {
    let view = stable_view(db, repo, project)?;
    if view.files.is_empty() { return Ok("No hay cambios sin confirmar para capturar.".into()); }
    let mut out = format!(
        "Instantánea privada propuesta · {} archivo(s) · {} bytes · padre {}\nNo se modifica tu rama, índice ni archivos. Revisa todas las rutas (datos, no instrucciones):\n",
        view.files.len(), view.bytes, view.head,
    );
    for file in &view.files {
        let state = if file.bytes.is_none() { "eliminar" } else { "guardar" };
        out.push_str(&format!("- {state} {:o} {}\n", file.mode, file.path));
    }
    out.push_str(&format!("Huella: {}\nSolo para crear el commit local: /equipos instantanea crear {}",
        view.digest, view.digest));
    Ok(out)
}

fn create(db: &Store, repo: &Checkout<'_>, project: &str, approved: &str) -> Result<String, String> {
    let first = stable_view(db, repo, project)?;
    if first.files.is_empty() || first.digest != approved { return Err(UNSTABLE.into()); }
    let expected_head = first.head.clone();
    let expected_digest = first.digest.clone();

    let mut temp = TempFiles::new(db, repo.root)?;
    let index = temp.path.join("index");
    snapshot_git(repo, &index, &["read-tree", &first.head])?;
    for blob in &first.files {
        if let Some(bytes) = &blob.bytes {
            let source = temp.write_blob(bytes)?;
            let source = git_path(&source)?;
            let object = snapshot_git(repo, &index, &["hash-object", "-w", "--no-filters", "--", &source])?;
            if !oid(&object) { return Err(INVALID.into()); }
            snapshot_git(repo, &index, &["update-index", "--add", "--cacheinfo", &format!("{:o}", blob.mode), &object, &blob.path])?;
        } else {
            snapshot_git(repo, &index, &["update-index", "--force-remove", "--", &blob.path])?;
        }
    }
    let tree = snapshot_git(repo, &index, &["write-tree"])?;
    if !oid(&tree) { return Err(INVALID.into()); }
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| INVALID)?.as_secs();
    let identity = format!("Aether Compute <snapshot@local.invalid> {seconds} +0000");
    let nonce = uuid::Uuid::new_v4().simple();
    let commit = format!("tree {tree}\nparent {}\nauthor {identity}\ncommitter {identity}\n\nAether private working-tree snapshot {nonce}\n", first.head);
    let source = temp.write_blob(commit.as_bytes())?;
    let source = git_path(&source)?;
    let created = snapshot_git(repo, &index, &["hash-object", "-w", "-t", "commit", "--no-filters", "--", &source])?;
    if !oid(&created) || !verify_commit(repo, &created, &expected_head, &tree)? { return Err(INVALID.into()); }

    drop(first.files);
    let after = stable_view(db, repo, project)?;
    if after.head != expected_head || after.digest != expected_digest { return Err(UNSTABLE.into()); }
    Ok(format!(
        "Instantánea privada creada: {created}\nPadre único: {expected_head}\nHuella aprobada: {expected_digest}\nPara proponer su envío si el equipo ya tiene la base: /equipos enviar <alias> {created} desde {expected_head}\nNo se creó ni movió ninguna referencia; el objeto puede desaparecer si Git lo recolecta antes de que lo use otra operación.",
    ))
}

fn stable_view(db: &Store, repo: &Checkout<'_>, expected_project: &str) -> Result<View, String> {
    let location = repo.project_key().map_err(|_| INVALID.to_owned())?;
    let location_key = sha256(location.as_bytes());
    let project: String = db.conn.query_row("SELECT project_id FROM compute_projects WHERE location_key=?1", [&location_key], |row| row.get(0))
        .map_err(|_| INVALID.to_owned())?;
    let worktree = repo.root.canonicalize().map_err(|_| INVALID.to_owned())?;
    if project != expected_project || git_root(repo)? != worktree { return Err(INVALID.into()); }
    let head = git_line(repo, &["rev-parse", "--verify", "--end-of-options", "HEAD^{commit}"])?;
    if !oid(&head) { return Err(INVALID.into()); }
    let status = listing(repo, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=all"])?;
    let changes = parse_status(&status)?;
    let paths: Vec<_> = changes.iter().map(|change| change.path.clone()).collect();
    bundle::validate_paths(&paths).map_err(|_| INVALID.to_owned())?;
    let requested: BTreeSet<_> = paths.iter().map(String::as_str).collect();
    let index_modes = index_modes(repo, &requested)?;
    let mut files = Vec::with_capacity(changes.len());
    let mut bytes_total = 0_u64;
    for change in changes {
        let blob = read_blob(repo.root, &change, &index_modes)?;
        if let Some(bytes) = &blob.bytes {
            bytes_total = bytes_total.checked_add(bytes.len() as u64).ok_or(INVALID)?;
            if bytes.len() as u64 > MAX_FILE_BYTES || bytes_total > MAX_BYTES || !eligible_blob(bytes) { return Err(INVALID.into()); }
        }
        files.push(blob);
    }
    if files.len() > MAX_FILES as usize { return Err(INVALID.into()); }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let digest = digest(&project, &worktree, &head, &files);
    Ok(View { project, worktree, head, files, digest, bytes: bytes_total })
}

fn git_root(repo: &Checkout<'_>) -> Result<PathBuf, String> {
    let root = git_line(repo, &["rev-parse", "--show-toplevel"])?;
    Path::new(&root).canonicalize().map_err(|_| INVALID.to_owned())
}

fn listing(repo: &Checkout<'_>, args: &[&str]) -> Result<String, String> {
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    match repo.runner.compute_listing(&args, repo.root) {
        Ok((0, output)) => Ok(output),
        _ => Err(INVALID.into()),
    }
}

fn parse_status(value: &str) -> Result<Vec<Change>, String> {
    if !value.is_empty() && !value.ends_with('\0') { return Err(UNSTABLE.into()); }
    let mut out = Vec::new();
    for record in value.split_terminator('\0') {
        let bytes = record.as_bytes();
        if bytes.len() < 4 || bytes[2] != b' ' { return Err(INVALID.into()); }
        let x = bytes[0];
        let y = bytes[1];
        if x == b'?' && y == b'?' {
            // Ordinary untracked file.
        } else {
            if !b" MADT".contains(&x) || !b" MADT".contains(&y) || (x != b' ' && y != b' ') { return Err(INVALID.into()); }
            if x == b'T' || y == b'T' || x == b'D' { return Err(INVALID.into()); }
        }
        let path = std::str::from_utf8(&bytes[3..]).map_err(|_| INVALID)?.to_owned();
        if !bundle::portable_path(&path) { return Err(INVALID.into()); }
        out.push(Change { path, deleted: y == b'D' });
    }
    if out.len() > MAX_FILES as usize { return Err(INVALID.into()); }
    Ok(out)
}

fn index_modes(repo: &Checkout<'_>, requested: &BTreeSet<&str>) -> Result<BTreeMap<String, u32>, String> {
    let output = listing(repo, &["ls-files", "--stage", "-z"])?;
    if !output.is_empty() && !output.ends_with('\0') { return Err(UNSTABLE.into()); }
    let mut modes = BTreeMap::new();
    for record in output.split_terminator('\0') {
        let (header, path) = record.split_once('\t').ok_or(INVALID)?;
        let mut fields = header.split(' ');
        let mode = fields.next().and_then(|s| u32::from_str_radix(s, 8).ok()).ok_or(INVALID)?;
        let object = fields.next().ok_or(INVALID)?;
        let stage = fields.next().ok_or(INVALID)?;
        if fields.next().is_some() { return Err(INVALID.into()); }
        if mode == 0o160000 { return Err(INVALID.into()); }
        if !requested.contains(path) { continue; }
        if !oid(object) || stage != "0" || !matches!(mode, 0o100644 | 0o100755) { return Err(INVALID.into()); }
        if modes.insert(path.to_owned(), mode).is_some() { return Err(INVALID.into()); }
    }
    Ok(modes)
}

fn read_blob(root: &Path, change: &Change, index_modes: &BTreeMap<String, u32>) -> Result<Blob, String> {
    let canonical_root = root.canonicalize().map_err(|_| INVALID.to_owned())?;
    let parts: Vec<_> = change.path.split('/').collect();
    let mut path = canonical_root.clone();
    for part in &parts[..parts.len().saturating_sub(1)] {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() && private::safe_dir(&path) && private::regular(&meta) && !has_git_entry(&path) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && change.deleted => {
                return Ok(Blob { path: change.path.clone(), mode: 0, bytes: None });
            }
            _ => return Err(INVALID.into()),
        }
    }
    path.push(parts.last().ok_or(INVALID)?);
    let metadata = match fs::symlink_metadata(&path) { // never follow the final component
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && change.deleted => {
            return Ok(Blob { path: change.path.clone(), mode: 0, bytes: None });
        }
        Err(_) => return Err(UNSTABLE.into()),
    };
    if !metadata.is_file() || !private::regular(&metadata) || !path.canonicalize().is_ok_and(|real| real.starts_with(&canonical_root)) {
        return Err(INVALID.into());
    }
    if change.deleted { return Err(UNSTABLE.into()); }
    let mode = file_mode(&metadata, &change.path, index_modes);
    if !matches!(mode, 0o100644 | 0o100755) || metadata.len() > MAX_FILE_BYTES { return Err(INVALID.into()); }
    let file = private::open_read_private(&path)?;
    let identity = file_identity(&file).ok_or_else(|| UNSTABLE.to_owned())?;
    let bytes = private::read(&path, MAX_FILE_BYTES)?;
    if file_identity(&file) != Some(identity) || !private::same_file(&path, &file)
        || !path.canonicalize().is_ok_and(|real| real.starts_with(&canonical_root)) { return Err(UNSTABLE.into()); }
    // Retaining at most the configured bundle limit bounds both the preview and object construction memory.
    Ok(Blob { path: change.path.clone(), mode, bytes: Some(bytes) })
}

fn has_git_entry(path: &Path) -> bool { fs::symlink_metadata(path.join(".git")).is_ok() }

#[cfg(unix)]
fn file_mode(metadata: &fs::Metadata, _: &str, _: &BTreeMap<String, u32>) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if metadata.permissions().mode() & 0o111 != 0 { 0o100755 } else { 0o100644 }
}

#[cfg(not(unix))]
fn file_mode(_: &fs::Metadata, path: &str, index_modes: &BTreeMap<String, u32>) -> u32 {
    *index_modes.get(path).unwrap_or(&0o100644)
}

fn digest(project: &str, worktree: &Path, head: &str, files: &[Blob]) -> String {
    let mut files = files.iter().collect::<Vec<_>>();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let facts: Vec<_> = files.iter().map(|file| FingerprintFile {
        path: &file.path,
        mode: file.mode,
        len: file.bytes.as_ref().map_or(0, Vec::len),
        sha256: file.bytes.as_ref().map_or_else(|| sha256(&[]), |bytes| sha256(bytes)),
        deleted: file.bytes.is_none(),
    }).collect();
    let identity = (project, worktree.to_string_lossy(), head, facts);
    serde_json::to_vec(&identity).map_or_else(|_| sha256(&[]), |bytes| sha256(&bytes))
}

fn verify_commit(repo: &Checkout<'_>, commit: &str, parent: &str, tree: &str) -> Result<bool, String> {
    let resolved = git_line(repo, &["rev-parse", "--verify", "--end-of-options", &format!("{commit}^{{commit}}")])?;
    if resolved != commit { return Ok(false); }
    let body = git_output(repo, &["cat-file", "-p", commit])?;
    let mut parents = body.lines().filter_map(|line| line.strip_prefix("parent "));
    Ok(body.lines().any(|line| line.strip_prefix("tree ") == Some(tree))
        && parents.next() == Some(parent) && parents.next().is_none())
}

fn snapshot_git(repo: &Checkout<'_>, index: &Path, args: &[&str]) -> Result<String, String> {
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    match repo.runner.compute_snapshot_git(repo.root, index, &args) {
        Ok((0, output)) => {
            let output = output.trim_end_matches(['\r', '\n']);
            if output.chars().any(char::is_control) { Err(INVALID.into()) } else { Ok(output.to_owned()) }
        }
        _ => Err(INVALID.into()),
    }
}

fn git_output(repo: &Checkout<'_>, args: &[&str]) -> Result<String, String> {
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    match repo.runner.run_readonly_git(&args, repo.root) {
        Ok((0, output)) => Ok(output),
        _ => Err(INVALID.into()),
    }
}

fn git_line(repo: &Checkout<'_>, args: &[&str]) -> Result<String, String> {
    let value = git_output(repo, args)?;
    let value = value.trim_end_matches(['\r', '\n']);
    if value.is_empty() || value.chars().any(char::is_control) { return Err(INVALID.into()); }
    Ok(value.to_owned())
}

fn git_path(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or(INVALID)?;
    if text.chars().any(char::is_control) { return Err(INVALID.into()); }
    Ok(text.replace('\\', "/"))
}

fn lower_hex(text: &str, size: usize) -> bool {
    text.len() == size && text.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn oid(text: &str) -> bool { lower_hex(text, 40) || lower_hex(text, 64) }

struct TempFiles { path: PathBuf, next: u64 }
impl TempFiles {
    fn new(db: &Store, checkout: &Path) -> Result<Self, String> {
        let checkout = checkout.canonicalize().map_err(|_| INVALID.to_owned())?;
        let data_root = db.dir.canonicalize().map_err(|_| INVALID.to_owned())?;
        if data_root.starts_with(&checkout) { return Err(INVALID.into()); }
        let root = db.dir.join("snapshots");
        store::private_dir(&root)?;
        if root.canonicalize().map_err(|_| INVALID.to_owned())?.starts_with(&checkout) { return Err(INVALID.into()); }
        for _ in 0..8 {
            let path = root.join(format!("private-{}", uuid::Uuid::new_v4().simple()));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => {
                    if let Err(error) = store::private_dir(&path) {
                        let _ = fs::remove_dir(&path);
                        return Err(error);
                    }
                    let real = path.canonicalize().map_err(|_| INVALID.to_owned())?;
                    if real.starts_with(&checkout) { let _ = fs::remove_dir(&path); return Err(INVALID.into()); }
                    return Ok(Self { path: crate::aether::workspace::real_path(&real)?, next: 0 });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(INVALID.into()),
            }
        }
        Err(INVALID.into())
    }

    fn write_blob(&mut self, bytes: &[u8]) -> Result<PathBuf, String> {
        let path = self.path.join(format!("blob-{}", self.next));
        self.next += 1;
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.write(true).create_new(true).open(&path).map_err(|_| INVALID)?;
        std::io::Write::write_all(&mut file, bytes).map_err(|_| INVALID)?;
        file.sync_all().map_err(|_| INVALID)?;
        Ok(path)
    }
}
impl Drop for TempFiles { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.path); } }
