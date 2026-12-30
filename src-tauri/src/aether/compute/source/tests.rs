use super::*;
use std::sync::Mutex;

const SHA: &str = "1234567890123456789012345678901234567890";
const CONTROL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Local {
    dirty: bool,
    origin: &'static str,
    refs: String,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Default for Local {
    fn default() -> Self {
        Self {
            dirty: false, origin: "git@github.com:team/project.git",
            refs: format!("refs/remotes/origin/HEAD:{CONTROL}\nrefs/remotes/origin/feature/test:{SHA}"),
            calls: Mutex::default(),
        }
    }
}

impl Runner for Local {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
        panic!("only isolated, read-only Git is permitted")
    }
    fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
        self.calls.lock().unwrap().push(args.to_vec());
        let line = args.join(" ");
        let output = if line.contains("status ") {
            if self.dirty { " M local" } else { "" }
        } else if line.contains("config ") {
            self.origin
        } else if line.contains("symbolic-ref ") {
            "refs/remotes/origin/main"
        } else if line.contains("for-each-ref ") {
            &self.refs
        } else if line.contains("merge-base ") || line.contains("refs/remotes/origin/main") {
            CONTROL
        } else if line.contains("rev-parse ") {
            SHA
        } else { panic!("unexpected Git operation: {line}") };
        Ok((0, output.into()))
    }
}

#[test]
fn a_draft_never_publishes_or_consults_github_and_requires_a_tracking_ref() {
    let mut git = Local::default();
    let repo = Checkout::new(&git, Path::new("."));
    let source = repo.github(SHA).unwrap();
    assert_eq!(source.slug, "team/project");
    assert_eq!(source.control, CONTROL);
    assert_eq!(source.default, "main");
    assert_eq!(source.branch, "feature/test");
    assert_eq!(source.tip, SHA);
    assert_eq!(source.base.as_deref(), Some(CONTROL));
    assert!(git.calls.lock().unwrap().iter().all(|c| !c.iter().any(|s| s == "push" || s == "fetch")));
    git.refs = format!("refs/remotes/origin/HEAD:{SHA}");
    assert!(Checkout::new(&git, Path::new(".")).github(SHA).is_err());
}

#[test]
fn dirty_head_is_not_selected_silently_but_an_explicit_commit_is_exact() {
    let git = Local { dirty: true, ..Local::default() };
    let repo = Checkout::new(&git, Path::new("."));
    let error = repo.select(None).unwrap_err();
    assert!(error.contains(SHA) && error.contains("copia esté limpia"), "{error}");
    assert!(!error.contains("/compilar") && !error.contains("github"), "{error}");
    assert_eq!(repo.select(Some(SHA)).unwrap(), SHA);
    for bad in ["HEAD", "main", "-v", "12345678", CONTROL] { assert!(repo.select(Some(bad)).is_err()); }
}

#[test]
fn unsupported_origins_are_not_repeated_into_the_chat() {
    for origin in ["https://test:private@github.com/a/b", "git@other.example:a/b", "https://github.com/a/b\nhttps://github.com/a/c"] {
        let git = Local { origin, ..Local::default() };
        let error = Checkout::new(&git, Path::new(".")).github(SHA).unwrap_err();
        assert!(!error.contains(origin) && !error.contains("private"));
    }
}

#[test]
fn a_saved_route_never_opens_a_different_host_or_arbitrary_api_path() {
    let git = Local::default();
    let original = Checkout::new(&git, Path::new(".")).github(SHA).unwrap();
    for slug in ["-owner/repo", "a/b/../c", "o/r?endpoint", "o/r#issue", "o//repo"] {
        let mut changed = original.clone();
        changed.slug = slug.into();
        assert!(changed.validate().is_err());
    }
    for branch in ["other#bad", "../../test", "-h", "aether-cloud/temporary"] {
        let mut changed = original.clone();
        changed.branch = branch.into();
        assert!(changed.validate().is_err());
    }
}

#[test]
fn an_explicit_published_branch_must_itself_contain_the_candidate_and_never_becomes_a_git_argument() {
    let git = Local {
        refs: format!("refs/remotes/origin/also:{SHA}\nrefs/remotes/origin/stable/next:{CONTROL}\nrefs/remotes/origin/main:{CONTROL}"),
        ..Local::default()
    };
    let repo = Checkout::new(&git, Path::new("."));
    assert_eq!(repo.github(SHA).unwrap().branch, "also");
    let source = repo.github_from(SHA, Some("stable/next")).unwrap();
    assert_eq!(source.branch, "stable/next");
    assert_eq!(source.tip, CONTROL);
    assert_eq!(source.default, "main");
    assert_eq!(source.control, CONTROL);
    for name in ["HEAD", "--all", "refs/heads/also", "origin/also", "missing", "Stable/next", "also..main"] {
        assert!(repo.github_from(SHA, Some(name)).is_err(), "{name}");
    }
    assert!(git.calls.lock().unwrap().iter().flatten().all(|arg| !arg.contains("stable/next")
        && !matches!(arg.as_str(), "push" | "fetch" | "checkout")));
}

#[test]
fn a_default_branch_that_moved_during_selection_is_not_a_coherent_proposal() {
    let git = Local { refs: format!("refs/remotes/origin/main:{SHA}"), ..Local::default() };
    let repo = Checkout::new(&git, Path::new("."));
    assert!(repo.github_from(SHA, Some("main")).is_err());
    assert!(repo.github(SHA).is_err());
}

#[test]
fn ancestors_samples_densely_through_48_caps_at_64_and_falls_back_to_origin_main_and_master() {
    struct History {
        commits: Vec<String>,
        present_ref: &'static str,
        merge_base: String,
    }
    impl Runner for History {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("only read-only git is allowed")
        }
        fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
            let line = args.join(" ");
            if line.contains("rev-list --first-parent") {
                return Ok((0, self.commits.join("\n")));
            }
            if line.contains("rev-parse --verify") {
                let wanted = format!("{}^{{commit}}", self.present_ref);
                if args.iter().any(|a| a == &wanted) {
                    return Ok((0, self.merge_base.clone()));
                }
                return Ok((128, String::new()));
            }
            if line.contains("merge-base ") {
                return Ok((0, self.merge_base.clone()));
            }
            panic!("unexpected git command: {line}")
        }
    }

    let commits: Vec<String> = (0..257).map(|i| format!("{i:040x}")).collect();
    let published = "f".repeat(40);
    for present_ref in ["refs/remotes/origin/HEAD", "refs/remotes/origin/main", "refs/remotes/origin/master"] {
        let runner = History { commits: commits.clone(), present_ref, merge_base: published.clone() };
        let sampled = Checkout::new(&runner, Path::new(".")).ancestors(&commits[0]);
        assert_eq!(sampled.len(), 64, "{present_ref}: must respect node MAX_SOURCES = 64");
        assert_eq!(sampled[0], commits[0]);
        // Every commit in 0..48 (including 33..47) must be densely sampled.
        for idx in 0..48 {
            assert_eq!(sampled[idx], commits[idx], "{present_ref}: missing dense commit {idx}");
        }
        // Stride 8 after 48.
        assert_eq!(sampled[48], commits[48], "{present_ref}");
        assert_eq!(sampled[49], commits[56], "{present_ref}");
        // Fallback merge-base is always retained within the 64-entry cap.
        assert_eq!(sampled.last(), Some(&published), "{present_ref}: merge-base missing");
    }
}
