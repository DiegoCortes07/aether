//! Safe inspection and execution arguments for a confirmed local branch merge.
use super::{branch_name, check_config, git};
use crate::aether::workspace::Runner;
use std::{path::Path, process::Command};

const INVALID: &str = "Indica una rama local válida distinta de la rama actual.";
const UNSAFE_CONFIG: &str = "No puedo integrar ramas mientras haya configuración de Git que pueda ejecutar programas durante la fusión.";
const PREFLIGHT: &str = "No pude confirmar que la integración local sea segura; revisa los conflictos o el historial y vuelve a intentarlo.";
const CONFLICTS: &str = "Las ramas tienen conflictos. No inicié la fusión ni cambié los archivos.";
const MAX_CONFLICT_PATHS: usize = 24;
const MAX_CONFLICT_PATH_BYTES: usize = 240;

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

/// With external LFS installed, only a fast-forward has a known result tree
/// before approval. Inspect all affected paths, including both sides of renames.
pub(super) fn check_lfs_fast_forward(runner: &dyn Runner, root: &Path, head: &str, tip: &str) -> Result<(), String> {
    let blocked = super::FILTERS;
    if git(runner, root, &["merge-base", "--is-ancestor", head, tip]).is_err() {
        return Err("Con filtros de Git LFS instalados solo puedo proponer un avance rápido.".into());
    }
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
pub(super) fn preflight(runner: &dyn Runner, root: &Path, head: &str, tip: &str, external_lfs: bool) -> Result<(), String> {
    if !crate::aether::git_tools::publish::oid(head) || !crate::aether::git_tools::publish::oid(tip) {
        return Err(PREFLIGHT.into());
    }
    let mut args = Vec::new();
    if external_lfs { args.extend(NO_LFS.map(str::to_owned)); }
    args.extend(["merge-tree", "--write-tree", "--name-only", "-z", head, tip].map(str::to_owned));
    // After the config guards and written approval, use the same effective merge
    // settings as the real command (notably merge.renames and global attributes).
    // run_readonly_git deliberately hides global and system configuration.
    match runner.run("git", &args, root) {
        Ok((0, out)) if out.split(['\0', '\n']).next().is_some_and(crate::aether::git_tools::publish::oid) => Ok(()),
        Ok((1, out)) => Err(conflict_summary(&out)),
        _ => Err(PREFLIGHT.into()),
    }
}

/// `--name-only -z` keeps conflict diagnostics separate from Git's messages and file contents.
/// Invalid, incomplete, or suspicious path output falls back to the path-free conflict message.
fn conflict_summary(output: &str) -> String {
    let Some(paths) = conflict_paths(output) else { return CONFLICTS.into(); };
    format!("Las ramas tienen conflictos en estas rutas locales: {}. No inicié la fusión ni cambié los archivos.", paths.join(", "))
}

fn conflict_paths(output: &str) -> Option<Vec<&str>> {
    let mut fields = output.split('\0');
    let tree = fields.next()?;
    if !crate::aether::git_tools::publish::oid(tree) { return None; }
    // Git terminates this section with an empty field, then emits diagnostics
    // (including commit messages and file names). None of that section is a path.
    let mut paths = Vec::new();
    for path in fields {
        if path.is_empty() { return (!paths.is_empty()).then_some(paths); }
        if paths.len() == MAX_CONFLICT_PATHS || !safe_conflict_path(path) { return None; }
        paths.push(path);
    }
    None
}

fn safe_conflict_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_CONFLICT_PATH_BYTES
        && !path.contains(['\\', ':'])
        && path.chars().all(|c| !c.is_control())
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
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
        assert!(preflight(&f, Path::new("repo"), OID, OID, false).is_err());
        assert_eq!(*f.calls.lock().unwrap(), vec![vec!["merge-tree", "--write-tree", "--name-only", "-z", OID, OID].into_iter().map(str::to_owned).collect::<Vec<_>>()]);
    }

    #[test]
    fn preflight_returns_only_safe_repo_relative_conflict_paths() {
        let output = format!("{OID}\0settings.ini\0\01\0settings.ini\0CONFLICT\0private-diagnostic\0");
        let f = Fake::new(vec![(1, &output)]);
        let why = preflight(&f, Path::new("repo"), OID, OID, false).unwrap_err();
        assert!(why.contains("settings.ini"), "{why}");
        assert!(!why.contains(OID) && !why.contains("private-diagnostic"), "{why}");
    }

    #[test]
    fn preflight_refuses_unsafe_conflict_paths_without_echoing_them() {
        let f = Fake::new(vec![(1, format!("{OID}\0../outside-secret.txt\0").as_str())]);
        let why = preflight(&f, Path::new("repo"), OID, OID, false).unwrap_err();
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
        let why = preflight(&DifferentSettings, Path::new("repo"), OID, OID, false).unwrap_err();
        assert!(why.contains("conflictos"));
    }

    #[test]
    fn lfs_fast_forward_pins_the_same_overrides_in_both_commands() {
        let f = Fake::new(vec![(0, OID)]);
        preflight(&f, Path::new("repo"), OID, OID, true).unwrap();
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
}
