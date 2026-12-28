//! Deterministic, bounded Git-pack creation for one already committed tip.
//! The caller still owns destination authorization and all transfer decisions.

use crate::aether::workspace::Runner;
use std::path::Path;

// Even legacy safety helpers that use Runner::run must go through the
// local-only Git boundary (no transports, hooks or inherited credentials).
struct Inspect<'a>(&'a dyn Runner);
impl Runner for Inspect<'_> {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if program != "git" { return Err("only local Git inspection is allowed".into()); }
        let mut local = vec!["-c".into(), "log.showSignature=false".into()];
        local.extend_from_slice(args);
        self.0.run_readonly_git(&local, cwd)
    }
}

pub const MAX_PACKAGE_BYTES: usize = 100 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub commits: usize,
}

/// Builds a Git pack for exactly `commit`, excluding an optional known ancestor.
/// No refs are changed and uncommitted index/worktree bytes are never inputs.
pub fn prepare(runner: &dyn Runner, checkout: &Path, commit: &str, base: Option<&str>) -> Result<Package, String> {
    if !checkout.is_absolute() || !valid_oid(commit) || base.is_some_and(|value| !valid_oid(value)) {
        return Err("invalid local pack identity".into());
    }
    verify_commit(runner, checkout, commit)?;
    if let Some(base) = base {
        verify_commit(runner, checkout, base)?;
        let args = vec!["merge-base".to_owned(), "--is-ancestor".into(), base.into(), commit.into()];
        match runner.run_readonly_git(&args, checkout) {
            Ok((0, _)) => {}
            _ => return Err("incremental pack base is not a known ancestor".into()),
        }
    }

    let tips = vec![commit.to_owned()];
    let known = base.map_or_else(Vec::new, |value| vec![value.to_owned()]);
    let commits = crate::aether::push_safety::inspect_outgoing(&Inspect(runner), checkout, &tips, &known)
        .map_err(|_| "the outgoing committed history failed safety inspection".to_owned())?;
    if commits == 0 { return Err("there are no new commits to package".into()); }
    reject_lfs_pointers(runner, checkout, commit, base, commits)?;

    let bytes = runner.local_compute_pack(checkout, commit, base)?;
    validate_pack(&bytes)?;
    Ok(Package { sha256: aether_run::sha256(&bytes), bytes, commits })
}

fn verify_commit(runner: &dyn Runner, checkout: &Path, commit: &str) -> Result<(), String> {
    let expression = format!("{commit}^{{commit}}");
    let args = vec!["rev-parse".into(), "--verify".into(), "--end-of-options".into(), expression];
    match runner.run_readonly_git(&args, checkout) {
        Ok((0, out)) if out.trim() == commit => Ok(()),
        _ => Err("the exact local commit is unavailable".into()),
    }
}

fn reject_lfs_pointers(runner: &dyn Runner, checkout: &Path, commit: &str, base: Option<&str>, expected: usize) -> Result<(), String> {
    let mut args = vec!["rev-list".to_owned(), "--max-count=257".into(), commit.into()];
    if let Some(base) = base { args.push(format!("^{base}")); }
    let (code, out) = runner.run_readonly_git(&args, checkout).map_err(|_| "outgoing commit list is unavailable".to_owned())?;
    let values: Vec<_> = out.lines().filter(|line| !line.is_empty()).collect();
    if code != 0 || values.len() != expected || values.len() > 256 || values.iter().any(|value| !valid_oid(value)) {
        return Err("outgoing commit list was incomplete or exceeded its limit".into());
    }
    let mut grep = vec!["grep".to_owned(), "-I".into(), "-l".into(), "-E".into(), "-e".into(),
        r"^version https://git-lfs\.github\.com/spec/v1[[:space:]]*$".into()];
    grep.extend(values.into_iter().map(str::to_owned));
    grep.push("--".into());
    match runner.run_readonly_git(&grep, checkout) {
        Ok((1, out)) if out.is_empty() => Ok(()),
        Ok((0, _)) => Err("Git LFS pointer found in outgoing history".into()),
        _ => Err("Git LFS inspection failed closed".into()),
    }
}

fn validate_pack(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 12 || bytes.len() > MAX_PACKAGE_BYTES || &bytes[..4] != b"PACK" {
        return Err("Git pack is empty, invalid, or exceeds the 100 MiB limit".into());
    }
    let version = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let objects = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if !matches!(version, 2 | 3) || objects == 0 { return Err("Git pack header is invalid".into()); }
    Ok(())
}

fn valid_oid(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests;
