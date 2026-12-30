//! Deterministic, bounded Git-pack creation for one already committed tip.
//! The caller still owns destination authorization and all transfer decisions.

use crate::aether::{push_safety::OutgoingFailure, workspace::Runner};
use std::{fmt, path::Path};

// Even legacy safety helpers that use Runner::run must go through the
// local-only Git boundary (no transports, hooks or inherited credentials).
struct Inspect<'a>(&'a dyn Runner);
impl Runner for Inspect<'_> {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if program != "git" { return Err("only local Git inspection is allowed".into()); }
        self.run_readonly_git(args, cwd)
    }

    fn run_readonly_git(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let mut local = vec!["-c".into(), "log.showSignature=false".into()];
        local.extend_from_slice(args);
        self.0.run_readonly_git(&local, cwd)
    }

    fn run_readonly_git_long(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let mut local = vec!["-c".into(), "log.showSignature=false".into()];
        local.extend_from_slice(args);
        self.0.run_readonly_git_long(&local, cwd)
    }
}

pub const MAX_PACKAGE_BYTES: usize = 100 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub commits: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PackError {
    InvalidIdentity,
    InvalidBase,
    NoNewCommits,
    Lfs,
    TooLarge,
    Safety(OutgoingFailure),
    Git(String),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentity => f.write_str("invalid local pack identity"),
            Self::InvalidBase => f.write_str("incremental pack base is not a known ancestor"),
            Self::NoNewCommits => f.write_str("there are no new commits to package"),
            Self::Lfs => f.write_str("Git LFS pointer found in outgoing history"),
            Self::TooLarge => f.write_str("Git pack exceeds the 100 MiB limit"),
            Self::Safety(failure) => f.write_str(&failure.compute_message(true)),
            Self::Git(msg) => f.write_str(msg),
        }
    }
}

/// Builds a Git pack for exactly `commit`, excluding an optional known ancestor.
/// No refs are changed and uncommitted index/worktree bytes are never inputs.
pub fn prepare(runner: &dyn Runner, checkout: &Path, commit: &str, base: Option<&str>) -> Result<Package, String> {
    prepare_detailed(runner, checkout, commit, base).map_err(|err| err.to_string())
}

pub(super) fn prepare_detailed(
    runner: &dyn Runner,
    checkout: &Path,
    commit: &str,
    base: Option<&str>,
) -> Result<Package, PackError> {
    if !checkout.is_absolute() || !valid_oid(commit) || base.is_some_and(|value| !valid_oid(value)) {
        return Err(PackError::InvalidIdentity);
    }
    verify_commit(runner, checkout, commit)?;
    if let Some(base) = base {
        verify_commit(runner, checkout, base)?;
        let args = vec!["merge-base".to_owned(), "--is-ancestor".into(), base.into(), commit.into()];
        match runner.run_readonly_git(&args, checkout) {
            Ok((0, _)) => {}
            _ => return Err(PackError::InvalidBase),
        }
    }

    let tips = vec![commit.to_owned()];
    let known = base.map_or_else(Vec::new, |value| vec![value.to_owned()]);
    let commits = crate::aether::push_safety::inspect_outgoing_detailed(&Inspect(runner), checkout, &tips, &known)
        .map_err(PackError::Safety)?;
    if commits == 0 { return Err(PackError::NoNewCommits); }
    reject_lfs_pointers(runner, checkout, commit, base, commits)?;

    let bytes = runner.local_compute_pack(checkout, commit, base).map_err(|why| {
        if why.contains("100 MiB") { PackError::TooLarge } else { PackError::Git(why) }
    })?;
    validate_pack(&bytes)?;
    Ok(Package { sha256: aether_run::sha256(&bytes), bytes, commits })
}

fn verify_commit(runner: &dyn Runner, checkout: &Path, commit: &str) -> Result<(), PackError> {
    let expression = format!("{commit}^{{commit}}");
    let args = vec!["rev-parse".into(), "--verify".into(), "--end-of-options".into(), expression];
    match runner.run_readonly_git(&args, checkout) {
        Ok((0, out)) if out.trim() == commit => Ok(()),
        _ => Err(PackError::Git("the exact local commit is unavailable".into())),
    }
}

fn reject_lfs_pointers(
    runner: &dyn Runner,
    checkout: &Path,
    commit: &str,
    base: Option<&str>,
    expected: usize,
) -> Result<(), PackError> {
    let mut args = vec!["rev-list".to_owned(), "--max-count=257".into(), commit.into()];
    if let Some(base) = base { args.push(format!("^{base}")); }
    let (code, out) = runner.run_readonly_git(&args, checkout)
        .map_err(|_| PackError::Git("outgoing commit list is unavailable".into()))?;
    let values: Vec<_> = out.lines().filter(|line| !line.is_empty()).collect();
    if code != 0 || values.len() != expected || values.len() > 256 || values.iter().any(|value| !valid_oid(value)) {
        return Err(PackError::Git("outgoing commit list was incomplete or exceeded its limit".into()));
    }
    let mut grep = vec!["grep".to_owned(), "-I".into(), "-l".into(), "-E".into(), "-e".into(),
        r"^version https://git-lfs\.github\.com/spec/v1[[:space:]]*$".into()];
    grep.extend(values.into_iter().map(str::to_owned));
    grep.push("--".into());
    match runner.run_readonly_git_long(&grep, checkout) {
        Ok((1, out)) if out.is_empty() => Ok(()),
        Ok((0, _)) => Err(PackError::Lfs),
        _ => Err(PackError::Git("Git LFS inspection failed closed".into())),
    }
}

fn validate_pack(bytes: &[u8]) -> Result<(), PackError> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(PackError::TooLarge);
    }
    if bytes.len() < 12 || &bytes[..4] != b"PACK" {
        return Err(PackError::Git("Git pack is empty, invalid, or exceeds the 100 MiB limit".into()));
    }
    let version = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let objects = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if !matches!(version, 2 | 3) || objects == 0 { return Err(PackError::Git("Git pack header is invalid".into())); }
    Ok(())
}

fn valid_oid(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests;
