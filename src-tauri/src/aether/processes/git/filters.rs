//! Guard local Git operations without executing filters, even on PCs with
//! system-wide Git LFS. Inspect effective attributes, not just filter names.
use crate::aether::workspace::Runner;
use std::path::Path;

// Share overrides across previews, private indices and actual commands. A
// filter that unexpectedly becomes necessary must fail, not copy an LFS pointer.
pub(super) const NO_LFS: [&str; 8] = [
    "-c", "filter.lfs.clean=", "-c", "filter.lfs.smudge=", "-c", "filter.lfs.process=", "-c", "filter.lfs.required=true",
];

/// Inspect all affected paths, including both sides of renames.
pub(super) fn check_trees(
    runner: &dyn Runner, root: &Path, head: &str, tip: &str, preserve_attributes: bool,
) -> Result<(), String> {
    let blocked = super::FILTERS;
    let names = ["diff-tree", "--no-commit-id", "--name-only", "--no-renames", "--no-ext-diff",
        "--no-textconv", "--ignore-submodules=none", "-r", "-z", head, tip, "--"].map(str::to_owned);
    let (code, paths) = runner.run_readonly_git(&names, root).map_err(|_| blocked)?;
    if code != 0 || (!paths.is_empty() && !paths.ends_with('\0')) { return Err(blocked.into()); }

    check_paths(runner, root, paths.split_terminator('\0'), &[View::Tree(head), View::Tree(tip)], preserve_attributes)
}

/// Git may take attributes from the index if the worktree no longer has
/// a matching file. Never infer either view from committed attributes.
pub(super) fn check_selection(runner: &dyn Runner, root: &Path, head: &str, paths: &[String]) -> Result<(), String> {
    check_paths(runner, root, paths.iter().map(String::as_str), &[View::Tree(head), View::Index, View::Worktree], false)
}

enum View<'a> { Tree(&'a str), Index, Worktree }

fn check_paths<'a>(
    runner: &dyn Runner, root: &Path, paths: impl Iterator<Item = &'a str>, views: &[View<'_>], preserve_attributes: bool,
) -> Result<(), String> {
    let blocked = super::FILTERS;
    let mut paths = paths.peekable();
    while paths.peek().is_some() {
        // Bound both Windows command lines and the runner's output buffer.
        let mut batch = Vec::new();
        let mut bytes = 0;
        while let Some(&path) = paths.peek() {
            if path.is_empty() || path.len() > 8_000 { return Err(blocked.into()); }
            if preserve_attributes && path.rsplit('/').next().is_some_and(|p| p.eq_ignore_ascii_case(".gitattributes")) {
                return Err("No puedo combinar cambios de .gitattributes con filtros LFS instalados.".into());
            }
            bytes += path.len() + 32;
            if bytes > 12_000 { break; }
            batch.push(path);
            paths.next();
        }
        for view in views {
            // check-attr evaluates attributes without running filters. Use the
            // effective configuration, including system/global and info/attributes.
            let mut args = vec!["check-attr".to_owned()];
            match view {
                View::Tree(rev) => args.push(format!("--source={rev}")),
                View::Index => args.push("--cached".into()),
                View::Worktree => {}
            }
            args.extend(["-z", "filter", "--"].map(str::to_owned));
            args.extend(batch.iter().map(|p| (*p).to_owned()));
            let (code, out) = runner.run("git", &args, root).map_err(|_| blocked)?;
            if code != 0 || !out.ends_with('\0') { return Err(blocked.into()); }
            let mut fields = out.split_terminator('\0');
            for path in &batch {
                if fields.next() != Some(*path) || fields.next() != Some("filter")
                    || !matches!(fields.next(), Some("unspecified" | "unset")) {
                    return Err(blocked.into());
                }
            }
            if fields.next().is_some() { return Err(blocked.into()); }
        }
    }
    Ok(())
}
