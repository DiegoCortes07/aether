//! Safe inspection and execution arguments for a confirmed local branch merge.
use super::{branch_name, check_config, git};
use crate::aether::workspace::{self, Runner};
use std::{path::Path, process::Command, sync::atomic::AtomicBool, time::Duration};

const INVALID: &str = "Indica una rama local válida distinta de la rama actual.";
const UNSAFE_CONFIG: &str = "No puedo integrar ramas mientras haya configuración de Git que pueda ejecutar programas durante la fusión.";
const PREFLIGHT: &str = "No pude confirmar que la integración local sea segura; revisa los conflictos o el historial y vuelve a intentarlo.";
const CONFLICTS: &str = "Las ramas tienen conflictos. No inicié la fusión ni cambié los archivos.";
const MAX_CONFLICT_PATHS: usize = 24;
const MAX_CONFLICT_PATH_BYTES: usize = 240;
const MAX_RESOLVED_FILE_BYTES: usize = 64 * 1024;

/// Read-only preview of the exact local source commit that an approved merge will use.
pub(super) fn inspect(runner: &dyn Runner, root: &Path, current: &str, source: &str) -> Result<String, String> {
    if current == source || source.starts_with("refs/") {
        return Err(INVALID.into());
    }
    branch_name(runner, root, source)?;
    // Git normalizes the final config component to lower case. Inspect names only:
    // neither a custom merge driver nor per-branch options belong in this recipe.
    let settings = ["config", "--name-only", "--get-regexp",
        r"^(merge\..*\.driver|branch\..*\.mergeoptions|merge\.verifysignatures)$"].map(str::to_owned);
    check_config(runner.run_readonly_git(&settings, root), UNSAFE_CONFIG)?;
    check_config(runner.run("git", &settings, root), UNSAFE_CONFIG)?;

    let reference = format!("refs/heads/{source}");
    let tip = git(runner, root, &["show-ref", "--verify", "--hash", &reference]).map_err(|_| INVALID)?;
    if !crate::aether::git_tools::publish::oid(&tip) { return Err(INVALID.into()); }
    Ok(tip)
}

// These overrides must be identical for the conflict probe and checkout. A
// filter that unexpectedly becomes necessary must fail, not copy an LFS pointer.
const NO_LFS: [&str; 8] = [
    "-c", "filter.lfs.clean=", "-c", "filter.lfs.smudge=", "-c", "filter.lfs.process=", "-c", "filter.lfs.required=true",
];

/// An installed LFS driver is not evidence the project uses it. Neither path
/// may run filters or ask Git to improvise the tree during checkout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LfsMerge {
    FastForward,
    PrepareCommit,
}

pub(super) fn lfs_merge(runner: &dyn Runner, root: &Path, head: &str, tip: &str) -> Result<LfsMerge, String> {
    let base = git(runner, root, &["merge-base", "--all", head, tip]).map_err(|_| PREFLIGHT)?;
    if !crate::aether::git_tools::publish::oid(&base) { return Err(PREFLIGHT.into()); }
    if base == head || base == tip {
        check_lfs_paths(runner, root, head, tip, LfsMerge::FastForward)?;
        return Ok(LfsMerge::FastForward);
    }
    // A single merge base and stable attributes let us inspect both sides
    // before approval. Check the actual result as well before advancing HEAD.
    for side in [head, tip] {
        check_lfs_paths(runner, root, &base, side, LfsMerge::PrepareCommit)?;
    }
    Ok(LfsMerge::PrepareCommit)
}

/// Inspect all affected paths, including both sides of renames.
pub(super) fn check_lfs_paths(
    runner: &dyn Runner, root: &Path, head: &str, tip: &str, mode: LfsMerge,
) -> Result<(), String> {
    let blocked = super::FILTERS;
    let names = ["diff-tree", "--no-commit-id", "--name-only", "--no-renames", "--no-ext-diff",
        "--no-textconv", "--ignore-submodules=none", "-r", "-z", head, tip, "--"].map(str::to_owned);
    let (code, paths) = runner.run_readonly_git(&names, root).map_err(|_| blocked)?;
    if code != 0 || (!paths.is_empty() && !paths.ends_with('\0')) { return Err(blocked.into()); }

    let mut paths = paths.split_terminator('\0').peekable();
    while paths.peek().is_some() {
        // Bound both Windows command lines and the runner's output buffer.
        let mut batch = Vec::new();
        let mut bytes = 0;
        while let Some(&path) = paths.peek() {
            if path.is_empty() || path.len() > 8_000 { return Err(blocked.into()); }
            if mode == LfsMerge::PrepareCommit && path.rsplit('/').next().is_some_and(|p| p.eq_ignore_ascii_case(".gitattributes")) {
                return Err("No puedo combinar cambios de .gitattributes con filtros LFS instalados.".into());
            }
            bytes += path.len() + 32;
            if bytes > 12_000 { break; }
            batch.push(path);
            paths.next();
        }
        for revision in [head, tip] {
            // check-attr evaluates attributes without running filters. Use the
            // effective configuration, including system/global and info/attributes.
            let mut args = vec!["check-attr".to_owned(), format!("--source={revision}"), "-z".into(), "filter".into(), "--".into()];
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

/// Check the pinned merge without changing the index, worktree, or refs. Git may write loose objects.
pub(super) fn preflight(
    runner: &dyn Runner, root: &Path, head: &str, tip: &str, lfs: Option<LfsMerge>,
) -> Result<Option<Preview>, String> {
    if !crate::aether::git_tools::publish::oid(head) || !crate::aether::git_tools::publish::oid(tip) {
        return Err(PREFLIGHT.into());
    }
    let mut args = Vec::new();
    if lfs.is_some() { args.extend(NO_LFS.map(str::to_owned)); }
    args.extend(["merge-tree", "--write-tree", "--name-only", "-z", head, tip].map(str::to_owned));
    // After the config guards and written approval, use the same effective merge
    // settings as the real command (notably merge.renames and global attributes).
    // run_readonly_git deliberately hides global and system configuration.
    match runner.run("git", &args, root) {
        Ok((0, out)) => {
            let tree = out.split(['\0', '\n']).next().filter(|v| crate::aether::git_tools::publish::oid(v)).ok_or(PREFLIGHT)?;
            Ok((lfs == Some(LfsMerge::PrepareCommit)).then(|| Preview { tree: tree.to_owned(), paths: Vec::new() }))
        }
        Ok((1, out)) if lfs != Some(LfsMerge::FastForward) => conflict_paths(&out).map(Some).ok_or_else(|| CONFLICTS.to_owned()),
        _ => Err(PREFLIGHT.into()),
    }
}

/// Build a two-parent merge commit from the exact preview. Only Git objects
/// and a private index are written; no checkout,
/// branch or user index changes until the supervised fast-forward.
#[derive(Debug)]
pub(super) struct Preview {
    tree: String,
    paths: Vec<String>,
}

impl Preview {
    pub(super) fn summary(&self) -> String {
        if self.paths.is_empty() { return "No inicié la fusión ni cambié los archivos.".to_owned(); }
        format!("Las ramas tienen conflictos en estas rutas locales: {}. No inicié la fusión ni cambié los archivos.", self.paths.join(", "))
    }
}

pub(super) fn resolve_commit(
    preview: &Preview,
    executable: &Path,
    root: &Path,
    head: &str,
    tip: &str,
    branch: &str,
    stop: &AtomicBool,
    resolver: &mut aether_worktrees::integrate::ConflictResolver<'_>,
) -> Result<String, String> {
    let tree = preview.tree.as_str();
    // A separate directory also contains any lock file left by an interrupted Git.
    let scratch = std::env::temp_dir().join(format!("aether-merge-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&scratch).map_err(|_| PREFLIGHT)?;
    let index = scratch.join("index");
    let run = |args: &[&str], input: &[u8]| -> Result<String, String> {
        let mut command = Command::new(executable);
        command.current_dir(root).args(["--no-replace-objects", "-c", "core.fsmonitor=false", "-c", "commit.gpgsign=false"])
            .args(NO_LFS).args(args);
        workspace::pin_git_env(&mut command);
        command.env_remove("GIT_CONFIG").env_remove("GIT_CONFIG_PARAMETERS")
            .env("GIT_INDEX_FILE", &index).env("GIT_ALLOW_PROTOCOL", "");
        // Only stdout may become file content. A diagnostic on stderr must never
        // become part of a blob or be sent to the conflict resolver.
        let output = crate::opencode_process::run_with_input(command, input, stop, Duration::from_secs(30), MAX_RESOLVED_FILE_BYTES)
            .map_err(|_| "No pude completar de forma segura la preparación de la fusión.".to_owned())?;
        if !output.success { return Err("Git rechazó la preparación aislada de la fusión.".into()); }
        String::from_utf8(output.bytes).map_err(|_| PREFLIGHT.into())
    };
    let result = (|| {
        run(&["read-tree", "--no-sparse-checkout", tree], b"")?;
        for file in &preview.paths {
            if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err("La resolución se canceló.".into()); }
            let entry = run(&["--literal-pathspecs", "ls-tree", "-z", tree, "--", file], b"")?;
            let (metadata, path) = entry.strip_suffix('\0').and_then(|s| s.split_once('\t')).ok_or(PREFLIGHT)?;
            let mut fields = metadata.split_whitespace();
            let mode = fields.next().ok_or(PREFLIGHT)?;
            if path != file || !matches!(mode, "100644" | "100755") || fields.next() != Some("blob") {
                return Err(CONFLICTS.into());
            }
            let oid = fields.next().filter(|v| crate::aether::git_tools::publish::oid(v)).ok_or(PREFLIGHT)?;
            let text = run(&["cat-file", "blob", oid], b"")?;
            if text.len() > MAX_RESOLVED_FILE_BYTES || text.as_bytes().contains(&0) { return Err(CONFLICTS.into()); }
            let mut pinned = |branch: &str, path: &str, hunk: &str, before: &str, after: &str| {
                if hunk.lines().next().and_then(|s| s.strip_prefix("<<<<<<< ")) != Some(head)
                    || hunk.lines().last().and_then(|s| s.strip_prefix(">>>>>>> ")) != Some(tip) {
                    return Err(format!("No puedo verificar los dos lados fijados del conflicto en {file}."));
                }
                resolver(branch, path, hunk, before, after)
            };
            let output = aether_worktrees::integrate::resolve_marked_text(&text, branch, file, &mut pinned)?;
            if output.len() > MAX_RESOLVED_FILE_BYTES { return Err(format!("La resolución de {file} excede el límite permitido.")); }
            let blob = run(&["hash-object", "-w", "--stdin"], output.as_bytes())?;
            let blob = blob.trim();
            if !crate::aether::git_tools::publish::oid(blob) { return Err(PREFLIGHT.into()); }
            run(&["update-index", "--add", "--cacheinfo", &format!("{mode},{blob},{file}")], b"")?;
        }
        let resolved_tree = run(&["write-tree"], b"")?;
        let resolved_tree = resolved_tree.trim();
        if !crate::aether::git_tools::publish::oid(resolved_tree) { return Err(PREFLIGHT.into()); }
        let changed = run(&["diff-tree", "--no-commit-id", "--name-only", "--no-renames", "-r", "-z", tree, resolved_tree], b"")?;
        if !changed.split_terminator('\0').eq(preview.paths.iter().map(String::as_str)) {
            return Err("La resolución produjo cambios fuera de las rutas de conflicto.".into());
        }
        let message = if preview.paths.is_empty() { format!("Merge local branch '{branch}'") }
            else { "Merge local with resolved text conflicts".into() };
        let commit = run(&["commit-tree", resolved_tree, "-p", head, "-p", tip, "-m", &message], b"")?;
        let commit = commit.trim();
        if !crate::aether::git_tools::publish::oid(commit) { return Err(PREFLIGHT.into()); }
        let metadata = run(&["rev-list", "--parents", "-n", "1", commit], b"")?;
        if !metadata.split_whitespace().eq([commit, head, tip]) { return Err(PREFLIGHT.into()); }
        Ok(commit.to_owned())
    })();
    let _ = std::fs::remove_file(&index);
    let _ = std::fs::remove_file(index.with_extension("lock"));
    let _ = std::fs::remove_dir(scratch);
    result
}

/// Git terminates the conflict paths with an empty field before diagnostics.
/// Do not interpret any part of the free-form diagnostics as a path or prompt.
fn conflict_paths(output: &str) -> Option<Preview> {
    let mut fields = output.split('\0');
    let tree = fields.next()?;
    if !crate::aether::git_tools::publish::oid(tree) { return None; }
    let mut paths = Vec::<String>::new();
    for path in fields {
        if path.is_empty() {
            return (!paths.is_empty()).then(|| Preview { tree: tree.to_owned(), paths });
        }
        if paths.len() == MAX_CONFLICT_PATHS || !safe_conflict_path(path) || paths.last().is_some_and(|last| last.as_str() >= path) {
            return None;
        }
        paths.push(path.to_owned());
    }
    None
}

fn safe_conflict_path(path: &str) -> bool {
    let candidate = Path::new(path);
    !path.is_empty() && path.len() <= MAX_CONFLICT_PATH_BYTES
        && !path.contains(['\\', ':'])
        && path.chars().all(|c| !c.is_control())
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && !crate::assistant::lookups::denied_anywhere(candidate)
        && candidate.components().all(|part| !crate::assistant::lookups::secretish(&part.as_os_str().to_string_lossy()))
        && crate::assistant::redact(path) == path
}

/// Configure a pre-pinned Git command; the caller owns process supervision and environment isolation.
pub(super) fn configure(command: &mut Command, current: &str, source: &str, tip: &str, external_lfs: bool) {
    if external_lfs { command.args(NO_LFS); }
    let mode = if external_lfs { "--ff-only" } else { "--ff" };
    command.args(["-c", "rerere.enabled=false", "merge", "--strategy=ort", mode, "--no-edit",
        "--no-stat", "--no-gpg-sign", "--no-autostash", "--no-overwrite-ignore", "-m"]);
    command.arg(format!("Merge local branch '{source}' into {current}")).arg(tip);
    command.env("GIT_MERGE_AUTOEDIT", "no").env("GIT_ALLOW_PROTOCOL", "");
}

pub(super) fn configure_resolved(command: &mut Command, commit: &str, external_lfs: bool) {
    if external_lfs { command.args(NO_LFS); }
    command.args(["-c", "rerere.enabled=false", "merge", "--ff-only", "--no-edit",
        "--no-stat", "--no-gpg-sign", "--no-autostash", "--no-overwrite-ignore"])
        .arg(commit)
        .env("GIT_MERGE_AUTOEDIT", "no").env("GIT_ALLOW_PROTOCOL", "");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake { answers: Mutex<Vec<(i32, String)>>, calls: Mutex<Vec<Vec<String>>> }
    impl Fake {
        fn new(answers: Vec<(i32, &str)>) -> Self {
            Self { answers: Mutex::new(answers.into_iter().map(|(c, s)| (c, s.into())).collect()), calls: Mutex::new(Vec::new()) }
        }
    }
    impl Runner for Fake {
        fn run(&self, _program: &str, args: &[String], _cwd: &Path) -> Result<(i32, String), String> { self.call(args) }
        fn run_readonly_git(&self, args: &[String], _cwd: &Path) -> Result<(i32, String), String> { self.call(args) }
    }
    impl Fake {
        fn call(&self, args: &[String]) -> Result<(i32, String), String> {
            self.calls.lock().unwrap().push(args.to_vec());
            Ok(self.answers.lock().unwrap().remove(0))
        }
    }

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";
    #[test]
    fn inspect_returns_only_a_verified_local_tip_after_safe_config_checks() {
        let f = Fake::new(vec![(0, ""), (1, ""), (1, ""), (0, OID)]);
        assert_eq!(inspect(&f, Path::new("repo"), "main", "topic").unwrap(), OID);
        let calls = f.calls.lock().unwrap();
        assert!(calls.iter().all(|a| !a.iter().any(|s| s == "--show-origin")));
        assert_eq!(calls.last().unwrap(), &["show-ref", "--verify", "--hash", "refs/heads/topic"]);
    }

    #[test]
    fn inspect_rejects_current_or_non_local_branch_without_running_git() {
        let f = Fake::new(vec![]);
        assert!(inspect(&f, Path::new("repo"), "main", "main").is_err());
        assert!(f.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn inspect_refuses_executable_merge_driver() {
        let f = Fake::new(vec![(0, ""), (1, ""), (0, "merge.custom.driver")]);
        assert!(inspect(&f, Path::new("repo"), "main", "topic").is_err());
        assert_eq!(f.calls.lock().unwrap().len(), 3);
    }

    #[test]
    fn preflight_uses_only_pinned_oids_and_refuses_conflicts() {
        let f = Fake::new(vec![(1, "CONFLICT")]);
        assert!(preflight(&f, Path::new("repo"), OID, OID, None).is_err());
        assert_eq!(*f.calls.lock().unwrap(), vec![vec!["merge-tree", "--write-tree", "--name-only", "-z", OID, OID].into_iter().map(str::to_owned).collect::<Vec<_>>()]);
    }

    #[test]
    fn preflight_returns_only_safe_repo_relative_conflict_paths() {
        let output = format!("{OID}\0settings.ini\0\01\0settings.ini\0CONFLICT\0private-diagnostic\0");
        let f = Fake::new(vec![(1, &output)]);
        let why = preflight(&f, Path::new("repo"), OID, OID, None).unwrap().unwrap().summary();
        assert!(why.contains("settings.ini"), "{why}");
        assert!(!why.contains(OID) && !why.contains("private-diagnostic"), "{why}");
    }

    #[test]
    fn preflight_refuses_unsafe_conflict_paths_without_echoing_them() {
        let f = Fake::new(vec![(1, format!("{OID}\0../outside-secret.txt\0").as_str())]);
        let why = preflight(&f, Path::new("repo"), OID, OID, None).unwrap_err();
        assert!(why.contains("No inicié la fusión"), "{why}");
        assert!(!why.contains("outside-secret"), "{why}");
    }

    #[test]
    fn a_clean_isolated_preview_cannot_overrule_a_conflict_under_effective_merge_settings() {
        // A rename + edit can merge cleanly by default but conflict with merge.renames=false.
        struct DifferentSettings;
        impl Runner for DifferentSettings {
            fn run(&self, program: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
                assert_eq!(program, "git");
                assert_eq!(args[0], "merge-tree");
                Ok((1, "CONFLICT (modify/delete)".into()))
            }
            fn run_readonly_git(&self, _: &[String], _: &Path) -> Result<(i32, String), String> {
                Ok((0, OID.into()))
            }
        }
        let why = preflight(&DifferentSettings, Path::new("repo"), OID, OID, None).unwrap_err();
        assert!(why.contains("conflictos"));
    }

    #[test]
    fn lfs_fast_forward_pins_the_same_overrides_in_both_commands() {
        let f = Fake::new(vec![(0, OID)]);
        preflight(&f, Path::new("repo"), OID, OID, Some(LfsMerge::FastForward)).unwrap();
        let mut command = Command::new("git");
        configure(&mut command, "main", "topic", OID, true);
        let args = command.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>();
        assert!(args.contains(&"--ff-only") && !args.contains(&"--ff"));
        for setting in ["filter.lfs.clean=", "filter.lfs.smudge=", "filter.lfs.process=", "filter.lfs.required=true"] {
            assert!(args.windows(2).any(|pair| pair == ["-c", setting]));
            assert!(f.calls.lock().unwrap()[0].windows(2).any(|pair| pair == ["-c", setting]));
        }
    }

    #[test]
    fn configured_merge_is_noninteractive_and_pins_the_tip() {
        let mut command = Command::new("git");
        configure(&mut command, "main", "topic", OID, false);
        let args = command.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(args.last(), Some(&OID));
        for option in ["--strategy=ort", "--ff", "--no-edit", "--no-gpg-sign", "--no-autostash", "--no-overwrite-ignore"] {
            assert!(args.contains(&option), "{option}");
        }
        assert!(!args.contains(&"topic"));
        assert_eq!(command.get_envs().find(|(k, _)| *k == "GIT_MERGE_AUTOEDIT").unwrap().1.unwrap(), "no");
    }

    #[test]
    fn resolved_merge_is_only_a_noninteractive_fast_forward_to_the_verified_commit() {
        let mut command = Command::new("git");
        configure_resolved(&mut command, OID, false);
        let args = command.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(args.last(), Some(&OID));
        assert!(args.contains(&"--ff-only") && args.contains(&"--no-overwrite-ignore"));
        assert!(!args.contains(&"--ff") && !args.iter().any(|arg| arg.contains("topic")));
        assert_eq!(command.get_envs().find(|(k, _)| *k == "GIT_MERGE_AUTOEDIT").unwrap().1.unwrap(), "no");
    }

    #[test]
    fn resolver_paths_are_literal_relative_and_not_protected() {
        assert!(safe_conflict_path("src/file.rs"));
        for path in ["../secret", "C:/secret", "src/.env", "src/name\nother", "src/a:b"] {
            assert!(!safe_conflict_path(path), "{path:?}");
        }
    }
}
