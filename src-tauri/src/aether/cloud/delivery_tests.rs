use super::*;
use std::sync::Mutex;

struct Git(Mutex<Vec<Vec<String>>>);

impl Runner for Git {
    fn run(&self, program: &str, args: &[String], _: &Path) -> Result<(i32, String), String> {
        assert_eq!(program, "git");
        assert!(args.contains(&"a".repeat(40)));
        self.0.lock().unwrap().push(args.to_vec());
        Ok((0, if args.contains(&"--check".to_owned()) { String::new() } else { "A small fix\n".into() }))
    }
}

#[test]
fn reads_only_the_named_commit_and_never_implies_remote_checks() {
    let git = Git(Mutex::default());
    let profile = super::super::Profile::parse(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cloud/git-only.json"))).unwrap();
    let row = capture(&git, Path::new("."), &profile, "aether/topic", &"a".repeat(40)).unwrap();
    assert_eq!(row.summary, "A small fix");
    assert!(!row.published);
    assert_eq!(row.pending.len(), 3);
    assert!(!row.checks.is_empty());
    assert!(capture(&git, Path::new("."), &profile, "develop", &"a".repeat(40)).is_err());
    assert!(capture(&git, Path::new("."), &profile, "aether/topic", "HEAD").is_err());
    assert_eq!(git.0.lock().unwrap().len(), 2);
}
