use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

pub(super) const MAX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const MAX_SOURCE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SNAPSHOT_METADATA_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct EntryStamp {
    bytes: u64,
    mode: u32,
    dev: u64,
    ino: u64,
    sha256: String,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceSnapshot {
    root_dev: u64,
    root_ino: u64,
    root_mode: u32,
    files: BTreeMap<PathBuf, EntryStamp>,
    total_bytes: u64,
    metadata_bytes: usize,
}

impl SourceSnapshot {
    /// Captures original regular files only; generated outputs and cache additions are outside the guard.
    pub(crate) fn capture(root: &Path, commit: &str) -> Result<Self, String> {
        let root_meta = private_root(root)?;
        let mut snapshot = Self {
            root_dev: root_meta.dev(),
            root_ino: root_meta.ino(),
            root_mode: root_meta.mode() & 0o7777,
            files: BTreeMap::new(),
            total_bytes: 0,
            metadata_bytes: 0,
        };
        let mut entries = 0usize;
        snapshot.walk(root, root, 0, &mut entries)?;
        let expected = aether_run::sha256(format!("{commit}\n").as_bytes());
        if !super::is_lower_hex(commit, 40)
            || snapshot.files.get(Path::new(".git/HEAD")).is_none_or(|file| file.sha256 != expected)
            || !snapshot.files.contains_key(Path::new(".git/config"))
        {
            return Err("private checkout Git identity files unavailable".into());
        }
        Ok(snapshot)
    }

    pub(crate) fn includes_all(&self, paths: &[&str]) -> bool {
        paths.iter().all(|name| self.files.contains_key(Path::new(name)))
    }

    /// Rechecks only the files captured before execution, so generated build/cache files and the Git index may change.
    pub(crate) fn validate(&self, root: &Path) -> Result<(), String> {
        let meta = private_root(root)?;
        if meta.dev() != self.root_dev
            || meta.ino() != self.root_ino
            || meta.mode() & 0o7777 != self.root_mode
        {
            return Err("checkout root identity changed".into());
        }
        for (relative, expected) in &self.files {
            let path = root.join(relative);
            validate_ancestors(root, relative)?;
            let mut bytes = 0u64;
            let actual = stamp_file(root, &path, &mut bytes)?;
            if &actual != expected {
                return Err("source file bytes or executable mode changed".into());
            }
        }
        Ok(())
    }

    fn walk(
        &mut self,
        root: &Path,
        directory: &Path,
        depth: usize,
        entries: &mut usize,
    ) -> Result<(), String> {
        if depth > super::MAX_TREE_DEPTH { return Err("source tree exceeds depth limit".into()); }
        for item in fs::read_dir(directory).map_err(|_| "source directory unavailable")? {
            let item = item.map_err(|_| "source directory unavailable")?;
            *entries = (*entries).checked_add(1).ok_or("source entry count overflow")?;
            if *entries > super::MAX_CHECKOUT_ENTRIES { return Err("source tree exceeds entry limit".into()); }
            let path = item.path();
            let name = item.file_name();
            let meta = fs::symlink_metadata(&path).map_err(|_| "source entry unavailable")?;
            if meta.file_type().is_symlink() { return Err("source tree contains a symlink".into()); }
            if directory == root && name == ".git" {
                validate_directory(&meta)?;
                for file in ["HEAD", "config"] {
                    let git_file = path.join(file);
                    let relative = PathBuf::from(".git").join(file);
                    self.add_file(root, &git_file, relative)?;
                    *entries = (*entries).checked_add(1).ok_or("source entry count overflow")?;
                    if *entries > super::MAX_CHECKOUT_ENTRIES { return Err("source tree exceeds entry limit".into()); }
                }
            } else if meta.is_dir() {
                validate_directory(&meta)?;
                self.walk(root, &path, depth + 1, entries)?;
            } else if meta.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .map_err(|_| "source path escaped checkout")?
                    .to_path_buf();
                self.add_file(root, &path, relative)?;
            } else {
                return Err("source tree contains a special file".into());
            }
        }
        Ok(())
    }

    fn add_file(&mut self, root: &Path, path: &Path, relative: PathBuf) -> Result<(), String> {
        if relative.as_os_str().len() > 4096 { return Err("source path exceeds length limit".into()); }
        let stamp = stamp_file(root, path, &mut self.total_bytes)?;
        self.metadata_bytes = self
            .metadata_bytes
            .checked_add(relative.as_os_str().len() + 192)
            .ok_or("source snapshot metadata overflow")?;
        if self.metadata_bytes > MAX_SNAPSHOT_METADATA_BYTES { return Err("source snapshot metadata exceeds limit".into()); }
        if self.files.insert(relative, stamp).is_some() {
            return Err("duplicate source path".into());
        }
        Ok(())
    }
}

fn validate_ancestors(root: &Path, relative: &Path) -> Result<(), String> {
    let mut current = root.to_path_buf();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err("source path is unsafe".into());
        };
        current.push(name);
        if components.peek().is_some() {
            let meta = fs::symlink_metadata(&current).map_err(|_| "source directory unavailable")?;
            validate_directory(&meta)?;
        }
    }
    Ok(())
}

fn private_root(root: &Path) -> Result<fs::Metadata, String> {
    if !root.is_absolute()
        || fs::canonicalize(root).map_err(|_| "checkout root unavailable")? != root
    {
        return Err("checkout root is not canonical".into());
    }
    let meta = fs::symlink_metadata(root).map_err(|_| "checkout root unavailable")?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
    {
        return Err("checkout root is not a private node-owned directory".into());
    }
    Ok(meta)
}

fn validate_directory(meta: &fs::Metadata) -> Result<(), String> {
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o022 != 0
    {
        return Err("source directory is unsafe".into());
    }
    Ok(())
}

fn stamp_file(root: &Path, path: &Path, total_bytes: &mut u64) -> Result<EntryStamp, String> {
    super::reject_symlink_components(root, path)?;
    let path_meta = fs::symlink_metadata(path).map_err(|_| "source file unavailable")?;
    if !path_meta.is_file()
        || path_meta.file_type().is_symlink()
        || path_meta.nlink() != 1
        || path_meta.uid() != unsafe { libc::geteuid() }
        || path_meta.mode() & 0o022 != 0
        || path_meta.len() > MAX_SOURCE_FILE_BYTES
    {
        return Err("source file is linked, writable, non-regular, or too large".into());
    }
    let next_total = (*total_bytes)
        .checked_add(path_meta.len())
        .ok_or("source byte count overflow")?;
    if next_total > MAX_SOURCE_BYTES {
        return Err("source snapshot exceeds byte limit".into());
    }
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    let mut file = options.open(path).map_err(|_| "source file unavailable")?;
    let opened = file.metadata().map_err(|_| "source file unavailable")?;
    if !opened.is_file()
        || opened.dev() != path_meta.dev()
        || opened.ino() != path_meta.ino()
        || opened.nlink() != 1
        || opened.mode() & 0o7777 != path_meta.mode() & 0o7777
        || opened.len() != path_meta.len()
    {
        return Err("source file changed while opening".into());
    }
    let capacity = usize::try_from(path_meta.len()).map_err(|_| "source file size overflow")?;
    let mut bytes = Vec::with_capacity(capacity);
    (&mut file)
        .take(MAX_SOURCE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "source file unreadable")?;
    let after = file.metadata().map_err(|_| "source file unavailable")?;
    if bytes.len() as u64 != path_meta.len()
        || after.dev() != opened.dev()
        || after.ino() != opened.ino()
        || after.nlink() != 1 || after.uid() != path_meta.uid()
        || after.len() != opened.len()
        || after.mode() & 0o7777 != opened.mode() & 0o7777
    {
        return Err("source file changed while reading".into());
    }
    *total_bytes = next_total;
    Ok(EntryStamp {
        bytes: path_meta.len(),
        mode: path_meta.mode() & 0o7777,
        dev: path_meta.dev(),
        ino: path_meta.ino(),
        sha256: aether_run::sha256(&bytes),
    })
}

pub(crate) fn release_outputs_absent(root: &Path, recipe: &str) -> Result<(), String> {
    private_root(root)?;
    let files = super::release_outputs(recipe).ok_or("unsupported release recipe")?;
    for name in files {
        let relative = super::release_relative(name, recipe);
        let mut current = root.to_path_buf();
        let components: Vec<_> = relative.components().collect();
        for (index, component) in components.iter().enumerate() {
            if !matches!(component, Component::Normal(_)) { return Err("release output path is unsafe".into()); }
            current.push(component.as_os_str());
            let meta = match fs::symlink_metadata(&current) {
                Ok(meta) => meta,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) => return Err("release output path unavailable".into()),
            };
            if meta.file_type().is_symlink() { return Err("release output path contains a symlink".into()); }
            if index + 1 == components.len() { return Err("release output was present before verification".into()); }
            if !meta.is_dir() { return Err("release output ancestor is not a directory".into()); }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
