//! One reviewed tree delta, not a free-form remote Git ref. Both ends also
//! have to verify the actual pack, tree, file types and single parent.
use crate::{is_lower_hex, sha256, Run};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

pub const MAX_FILES: u32 = 512;
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_BYTES: u64 = 100 * 1024 * 1024;
pub const CHUNK_BYTES: usize = 512 * 1024;
const INVALID: &str = "invalid or mismatched agent result";
const PATH_ERROR: &str = "unsafe or ambiguous file list";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub version: u8,
    pub run: String,
    pub attempt: u32,
    pub epoch: u64,
    pub spec_sha: String,
    pub project: String,
    /// The exact commit approved on the way out, including a private snapshot if used.
    pub base: String,
    /// Single-parent result, or the base itself for an explicit empty result.
    pub commit: String,
    /// Number of changed paths (no rename detection).
    pub files: u32,
    pub bytes: u64,
    pub sha256: String,
}

impl Bundle {
    pub fn parse(value: &serde_json::Value, run: &Run, spec_sha: &str) -> Result<Self, String> {
        let bundle: Self = serde_json::from_value(value.clone()).map_err(|_| INVALID)?;
        bundle.check(run, spec_sha)?;
        Ok(bundle)
    }

    pub fn check(&self, run: &Run, spec_sha: &str) -> Result<(), String> {
        run.validate()?;
        if self.version != 1 || self.attempt != 1 || self.epoch != run.epoch
            || crate::agent::recipe_profile(&run.recipe.name).is_none() || self.run != run.id || self.project != run.project
            || !is_lower_hex(&self.project, 64) || self.base != run.source_sha
            || !is_lower_hex(&self.commit, 40) || self.spec_sha != spec_sha
            || !is_lower_hex(&self.spec_sha, 64) || !is_lower_hex(&self.sha256, 64)
            || self.files > MAX_FILES || self.bytes > MAX_BYTES
        { return Err(INVALID.into()); }
        if self.files == 0 {
            if self.base != self.commit || self.bytes != 0 || self.sha256 != sha256(&[]) {
                return Err(INVALID.into());
            }
        } else if self.commit == self.base || self.bytes < 32 || self.sha256 == sha256(&[]) {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

/// A conservative intersection of Linux Git paths and ordinary Windows
/// names. Non-ASCII needs a normalization policy before it can be accepted.
pub fn portable_path(path: &str) -> bool {
    if path.is_empty() || path.len() > 240 || !path.is_ascii()
        || path.bytes().any(|b| b.is_ascii_control() || b"\\:<>|?*\"".contains(&b))
    { return false; }
    path.split('/').all(|part| {
        if part.is_empty() || part.ends_with([' ', '.']) || part.starts_with(' ') { return false; }
        let name = part.to_ascii_lowercase();
        let stem = name.split('.').next().unwrap_or("").trim_end();
        let device = matches!(stem, "nul" | "con" | "prn" | "aux" | "conin$" | "conout$" | "clock$")
            || (stem.len() == 4 && matches!(&stem[..3], "com" | "lpt") && stem.as_bytes()[3].is_ascii_digit());
        !device && !matches!(name.as_str(),
            ".git" | ".gitmodules" | ".gitattributes" | ".env" | ".ssh" | ".aws" | ".gnupg"
            | ".kube" | ".azure" | ".docker" | ".npmrc" | ".netrc" | ".pypirc" | ".codex"
            | "credentials.json" | "auth.json" | "id_rsa" | "id_ed25519")
            && !name.starts_with("git~") && !name.starts_with(".env.")
            && ![".pem", ".p12", ".pfx", ".key", ".keystore"].iter().any(|ext| name.ends_with(ext))
    })
}

/// Include parent directories in the case-fold check. Reject replacing a file
/// with a directory (or the reverse) rather than assuming platform semantics.
pub fn validate_paths(paths: &[String]) -> Result<(), String> {
    if paths.len() > MAX_FILES as usize { return Err(PATH_ERROR.into()); }
    let mut spelling = BTreeMap::new();
    let mut files = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    for path in paths {
        if !portable_path(path) || !files.insert(path.as_str()) { return Err(PATH_ERROR.into()); }
        for end in path.match_indices('/').map(|(i, _)| i).chain(std::iter::once(path.len())) {
            let name = &path[..end];
            if end != path.len() { dirs.insert(name); }
            if spelling.insert(name.to_ascii_lowercase(), name).is_some_and(|old| old != name) {
                return Err(PATH_ERROR.into());
            }
        }
    }
    if !files.is_disjoint(&dirs) { return Err(PATH_ERROR.into()); }
    Ok(())
}

/// Reject LFS pointers and obvious private-key envelopes even when the file
/// name looks harmless. This is not a general secret scanner.
pub fn eligible_blob(data: &[u8]) -> bool {
    data.len() as u64 <= MAX_FILE_BYTES
        && !data.starts_with(b"version https://git-lfs.github.com/spec/v1")
        && !data.split(|b| *b == b'\n').any(|line| {
            let line = line.trim_ascii();
            line.starts_with(b"-----BEGIN ") && line.ends_with(b"PRIVATE KEY-----")
        })
}
