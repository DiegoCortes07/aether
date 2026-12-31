use super::git::{self, Action};
use crate::aether::workspace::Runner;
use std::{path::Path, process::Command, sync::Mutex};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TARGET: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ORIGIN: &str = "https://github.com/acme/project.git";
const REWRITES: &str = r"config --name-only --get-regexp ^url\..*\.(insteadof|pushinsteadof)$";
const FILTERS: &str = r"config --name-only --get-regexp ^filter\..*\.(clean|process|smudge)$";
const LOCAL_FILTERS: &str = r"config --null --name-only --get-regexp ^filter\..*\.(clean|process|smudge|required)$";
const CREDENTIAL_HELPERS: &str = r"config --name-only --get-regexp ^credential(\..*)?\.helper$";
const STATUS: &str = "status --porcelain=v2 -z --untracked-files=all --no-renames --ignore-submodules=all";

#[derive(Default)]
struct Fake {
    replies: std::collections::HashMap<&'static str, (i32, String)>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn repo(root: &Path) -> Self {
        let mut runner = Self::default();
        runner.answer("rev-parse --show-toplevel", 0, &root.to_string_lossy());
        runner.answer("symbolic-ref --quiet --short HEAD", 0, "topic/current");
        runner.answer("rev-parse --verify HEAD", 0, HEAD);
        runner.answer("check-ref-format --branch topic/current", 0, "");
        runner.answer(FILTERS, 1, "");
        runner.answer(LOCAL_FILTERS, 1, "");
        runner.answer(STATUS, 0, "");
        runner
    }

    fn github(root: &Path) -> Self {
        let mut runner = Self::repo(root);
        runner.answer(REWRITES, 1, "");
        runner.answer(CREDENTIAL_HELPERS, 1, "");
        runner.answer("remote get-url --push origin", 0, ORIGIN);
        runner.answer("remote get-url --push --all origin", 0, ORIGIN);
        runner.answer("remote get-url --all origin", 0, ORIGIN);
        runner
    }

    fn answer(&mut self, cmd: &'static str, code: i32, output: &str) {
        self.replies.insert(cmd, (code, output.to_owned()));
    }
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[String], _cwd: &Path) -> Result<(i32, String), String> {
        assert_eq!(program, "git");
        let line = args.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        Ok(self.replies.get(line.as_str()).unwrap_or_else(|| panic!("unexpected command: {line}")).clone())
    }
}

fn argv(command: &Command) -> Vec<String> {
    command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
}

#[test]
fn switching_binds_both_tips_and_refuses_implicit_or_destructive_checkout() {
    let root = Path::new("C:/work/project");
    let mut runner = Fake::repo(root);
    runner.answer("check-ref-format --branch topic/next", 0, "");
    runner.answer("rev-parse --verify refs/heads/topic/next^{commit}", 0, TARGET);
    let action = Action::Switch("topic/next".into());
    let plan = git::inspect(&runner, root, &action).unwrap();
    assert_eq!(plan.branch, "topic/current");
    assert_eq!(plan.head, HEAD);
    assert_eq!(plan.target_oid.as_deref(), Some(TARGET));
    let command = plan.command(Path::new("/usr/bin/git"), root).unwrap();
    assert_eq!(argv(&command), ["switch", "--no-guess", "--no-overwrite-ignore", "--no-recurse-submodules", "--no-progress", "topic/next"]);
    runner.answer("rev-parse --verify refs/heads/topic/next^{commit}", 0, HEAD);
    assert_ne!(plan, git::inspect(&runner, root, &action).unwrap());
    runner.answer("rev-parse --verify refs/heads/topic/next^{commit}", 1, "");
    assert!(git::inspect(&runner, root, &action).is_err());
}

#[test]
fn pull_prepares_only_a_noninteractive_https_fast_forward_for_the_exact_verified_branch() {
    let root = Path::new("C:/work/project");
    let mut runner = Fake::github(root);
    let plan = git::inspect(&runner, root, &Action::Pull).unwrap();
    assert_eq!(plan.branch, "topic/current");
    assert_eq!(plan.head, HEAD);
    assert_eq!(plan.origin.as_deref(), Some(ORIGIN));
    let command = plan.command(Path::new("/usr/bin/git"), root).unwrap();
    assert_eq!(argv(&command), [
        "-c", "http.followRedirects=false", "-c", "core.askPass=",
        "-c", "branch.topic/current.mergeOptions=--no-overwrite-ignore",
        "pull", "--ff-only", "--no-rebase", "--no-autostash", "--no-recurse-submodules",
        "--no-edit", "--no-progress", "--no-tags", ORIGIN, "refs/heads/topic/current"
    ]);
    for (key, value) in [("GIT_TERMINAL_PROMPT", "0"), ("GIT_ALLOW_PROTOCOL", "https"),
                         ("GIT_CONFIG_VALUE_3", "false"), ("GCM_INTERACTIVE", "never")] {
        assert!(command.get_envs().any(|(k, v)| k == key && v == Some(std::ffi::OsStr::new(value))), "{key}");
    }
    runner.answer("rev-parse --verify HEAD", 0, TARGET);
    assert_ne!(plan, git::inspect(&runner, root, &Action::Pull).unwrap());
}

#[test]
fn unsafe_state_or_an_ambiguous_destination_refuses_without_contacting_a_remote() {
    let root = Path::new("C:/work/project");
    for (cmd, code, value) in [
        (STATUS, 0, "1 .M N... 100644 100644 100644 a b file\0"),
        ("symbolic-ref --quiet --short HEAD", 1, ""),
        (FILTERS, 0, "filter.custom.clean"),
        (FILTERS, 0, "filter.probe.smudge"),
        (FILTERS, 0, "filter.probe.process"),
        (REWRITES, 0, "url.other.insteadof"),
        (CREDENTIAL_HELPERS, 0, "credential.helper"),
        ("remote get-url --push origin", 0, "https://github.com@evil.example/acme/project.git"),
        ("remote get-url --all origin", 0, "https://github.com/other/project.git"),
        ("remote get-url --push --all origin", 0, "https://github.com/acme/project.git\nhttps://github.com/other/project.git"),
    ] {
        let mut runner = Fake::github(root);
        runner.answer(cmd, code, value);
        assert!(git::inspect(&runner, root, &Action::Pull).is_err(), "{cmd}");
        let calls = runner.calls.lock().unwrap();
        if cmd == FILTERS { assert!(!calls.iter().any(|call| call == STATUS)); }
        assert!(!calls.iter().any(|call| call.starts_with("fetch ") || call.starts_with("pull ") || call.starts_with("ls-remote")));
    }
}
