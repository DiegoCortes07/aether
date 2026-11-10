//! FNV-1a digest of a source tree. Shared by `build.rs` (which produces the build id) and the tests
//! (which recompute it), so the two can never disagree. Standard library only: `build.rs` includes this
//! file by path.
use std::io;
use std::path::{Path, PathBuf};

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

fn feed(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(PRIME))
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() { files(&path, out)?; } else { out.push(path); }
    }
    Ok(())
}

/// 16 lowercase hex digits over every file under `root`: its relative path (with `/`, sorted) and its
/// bytes, each length-prefixed so moving content between files changes the result.
pub fn of_tree(root: &Path) -> io::Result<String> {
    let mut paths = Vec::new();
    files(root, &mut paths)?;
    let mut named: Vec<(String, PathBuf)> = paths.into_iter()
        .map(|p| (p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"), p))
        .collect();
    named.sort();
    let mut hash = OFFSET;
    for (name, path) in named {
        let bytes = std::fs::read(path)?;
        hash = feed(hash, &(name.len() as u64).to_le_bytes());
        hash = feed(hash, name.as_bytes());
        hash = feed(hash, &(bytes.len() as u64).to_le_bytes());
        hash = feed(hash, &bytes);
    }
    Ok(format!("{hash:016x}"))
}
