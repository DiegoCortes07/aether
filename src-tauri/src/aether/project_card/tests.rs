use super::*;
use crate::aether::workspace::Runner;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const GIT_BRANCH: &str = "git symbolic-ref --quiet --short HEAD";
const GIT_LOG: &str = "git log -n 5 --name-only --format=%x01%h%x1f%as%x1f%an%x1f%s";
const GIT_STATUS: &str = "git status --porcelain";
const GIT_BRANCHES: &str = "git branch --format=%(HEAD)%(refname:short)";

/// What `GIT_LOG` prints: `\x01hash\x1fdate\x1fauthor\x1fsubject`, a blank line, then that commit's files.
fn log_out(commits: &[(&str, &str, &str, &str, &[&str])]) -> String {
    commits.iter().map(|(h, d, a, s, files)| format!("\x01{h}\x1f{d}\x1f{a}\x1f{s}\n\n{}\n", files.join("\n"))).collect::<Vec<_>>().join("\n")
}

const SK_TOKEN: &str = "sk-abcdefghijklmnopqrstuvwxyz0123456789";

/// Answers only the exact command lines it was given; anything else is "not a repository". Records every call.
struct Fake { calls: Mutex<Vec<(String, PathBuf)>>, answers: Vec<(String, Result<(i32, String), String>)> }
impl Fake {
    fn offline() -> Self { Self { calls: Mutex::new(vec![]), answers: vec![] } }
    fn with(mut self, line: &str, code: i32, out: &str) -> Self { self.answers.push((line.to_owned(), Ok((code, out.to_owned())))); self }
    fn failing(mut self, line: &str, err: &str) -> Self { self.answers.push((line.to_owned(), Err(err.to_owned()))); self }
    fn calls(&self) -> Vec<(String, PathBuf)> { self.calls.lock().unwrap().clone() }
}
impl Runner for Fake {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.lock().unwrap().push((line.clone(), cwd.to_path_buf()));
        for (key, answer) in &self.answers {
            if *key == line { return answer.clone(); }
        }
        Ok((128, "fatal: not a git repository (or any of the parent directories): .git".into()))
    }
}

/// A real folder named `name` inside a fresh temp folder; the whole temp folder goes away on drop.
struct Scratch { root: PathBuf, dir: PathBuf }
impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("agent-radar-card-test-{}", uuid::Uuid::new_v4()));
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self { root, dir }
    }
    fn dir(&self) -> &Path { &self.dir }
    fn write(&self, name: &str, content: impl AsRef<[u8]>) { std::fs::write(self.dir.join(name), content).unwrap(); }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

fn card(s: &Scratch) -> ProjectCard { build_card(&Fake::offline(), s.dir()).unwrap() }
fn card_with(s: &Scratch, fake: &Fake) -> ProjectCard { build_card(fake, s.dir()).unwrap() }
fn stack(c: &ProjectCard) -> Vec<&str> { c.stack.iter().map(String::as_str).collect() }
fn deps(c: &ProjectCard) -> Vec<(&str, &str)> { c.dependencies.iter().map(|d| (d.name.as_str(), d.version.as_str())).collect() }
fn cmds(c: &ProjectCard) -> Vec<(&str, &str)> { c.commands.iter().map(|(n, l)| (n.as_str(), l.as_str())).collect() }
/// Every place the card can leak through: its fields and its text.
fn everything(c: &ProjectCard) -> String { format!("{c:?}\n{}", card_text(c, 100_000)) }
fn lines(n: usize, f: impl Fn(usize) -> String) -> String { (0..n).map(f).collect::<Vec<_>>().join("\n") }

// ---- 1: name, path, not a directory ----

#[test]
fn name_is_the_folder_name_and_path_is_the_directory_as_given() {
    let s = Scratch::new("alpha-service");
    let c = card(&s);
    assert_eq!(c.name, "alpha-service");
    assert_eq!(c.path, s.dir().to_string_lossy().into_owned());
}

#[test]
fn a_file_or_a_missing_path_is_not_a_directory_and_runs_nothing() {
    let s = Scratch::new("p");
    s.write("file.txt", "x");
    let fake = Fake::offline();
    assert_eq!(build_card(&fake, &s.dir().join("file.txt")).unwrap_err(), CardError::NotADirectory);
    assert_eq!(build_card(&fake, &s.dir().join("missing")).unwrap_err(), CardError::NotADirectory);
    assert!(fake.calls().is_empty());
}

// ---- 2: stack ----

#[test]
fn no_manifest_gives_an_empty_stack() {
    let s = Scratch::new("p");
    s.write("README.md", "# Hi\n");
    s.write("notes.txt", "x");
    assert!(card(&s).stack.is_empty());
}

#[test]
fn each_manifest_gives_its_label() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[package]\nname = \"p\"\n");
    assert_eq!(stack(&card(&s)), ["rust"]);
    let s = Scratch::new("p");
    s.write("package.json", r#"{"name":"p"}"#);
    assert_eq!(stack(&card(&s)), ["node"]);
    let s = Scratch::new("p");
    s.write("pyproject.toml", "[project]\nname = \"p\"\n");
    assert_eq!(stack(&card(&s)), ["python"]);
    let s = Scratch::new("p");
    s.write("requirements.txt", "requests\n");
    assert_eq!(stack(&card(&s)), ["python"]);
    let s = Scratch::new("p");
    s.write("go.mod", "module example.invalid/p\n");
    assert_eq!(stack(&card(&s)), ["go"]);
}

#[test]
fn typescript_comes_from_tsconfig_or_from_a_typescript_dependency() {
    let s = Scratch::new("p");
    s.write("package.json", r#"{"name":"p"}"#);
    s.write("tsconfig.json", "{}");
    assert_eq!(stack(&card(&s)), ["node", "typescript"]);

    let s = Scratch::new("p");
    s.write("package.json", r#"{"devDependencies":{"typescript":"^5"}}"#);
    assert_eq!(stack(&card(&s)), ["node", "typescript"]);

    let s = Scratch::new("p");
    s.write("package.json", r#"{"dependencies":{"typescript":"^5"}}"#);
    assert_eq!(stack(&card(&s)), ["node", "typescript"]);

    // A tsconfig without a package.json is not a node project.
    let s = Scratch::new("p");
    s.write("tsconfig.json", "{}");
    assert!(card(&s).stack.is_empty());
}

#[test]
fn framework_labels_follow_the_dependencies_in_a_fixed_order() {
    let s = Scratch::new("p");
    s.write("package.json", r#"{"dependencies":{"tauri":"1","vue":"3","react":"18"},"devDependencies":{"svelte":"4","next":"14","left-pad":"1"}}"#);
    assert_eq!(stack(&card(&s)), ["node", "next", "react", "vue", "svelte", "tauri"]);
}

#[test]
fn several_manifests_keep_the_fixed_order_without_duplicates() {
    let s = Scratch::new("p");
    s.write("go.mod", "module example.invalid/p\n");
    s.write("requirements.txt", "requests\n");
    s.write("pyproject.toml", "[project]\nname = \"p\"\n");
    s.write("tsconfig.json", "{}");
    s.write("package.json", r#"{"dependencies":{"react":"18"},"devDependencies":{"typescript":"5"}}"#);
    s.write("Cargo.toml", "[package]\nname = \"p\"\n");
    assert_eq!(stack(&card(&s)), ["rust", "node", "typescript", "react", "python", "go"]);
}

#[test]
fn a_broken_package_json_still_counts_as_node() {
    let s = Scratch::new("p");
    s.write("package.json", "{ not json");
    let c = card(&s);
    assert_eq!(stack(&c), ["node"]);
    assert!(c.dependencies.is_empty());
    assert!(c.commands.is_empty());
}

// ---- 3: dependencies ----

#[test]
fn cargo_dependencies_and_dev_dependencies_with_versions_sorted_by_name() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", r#"[package]
name = "demo"
version = "0.1.0"

[dependencies]
serde = { version = "1", features = ["derive"] }
anyhow = "1.0.80" # trailing comment
# a full-line comment
local-lib = { path = "../local-lib" }
remote = { git = "https://example.invalid/remote.git" }

[dev-dependencies]
tempfile = "3"

[features]
default = ["serde"]
"#);
    assert_eq!(deps(&card(&s)), [("anyhow", "1.0.80"), ("local-lib", "path"), ("remote", "git"), ("serde", "1"), ("tempfile", "3")]);
}

#[test]
fn package_json_dependencies_and_dev_dependencies_sorted_by_name() {
    let s = Scratch::new("p");
    s.write("package.json", r#"{"name":"demo","version":"1.0.0","dependencies":{"zod":"^3.22.0","react":"18.2.0"},"devDependencies":{"vitest":"~1.0.0","@types/node":"^20"}}"#);
    assert_eq!(deps(&card(&s)), [("@types/node", "^20"), ("react", "18.2.0"), ("vitest", "~1.0.0"), ("zod", "^3.22.0")]);
}

#[test]
fn cargo_and_package_json_dependencies_are_merged_and_sorted() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nanyhow = \"1\"\n");
    s.write("package.json", r#"{"dependencies":{"lodash":"4"}}"#);
    // package.json is read first: only the global sort puts the Cargo dependency before it.
    assert_eq!(deps(&card(&s)), [("anyhow", "1"), ("lodash", "4")]);
}

#[test]
fn at_most_forty_dependencies_the_first_forty_by_name() {
    let s = Scratch::new("p");
    let body = (0..60).map(|i| format!("\"dep{i:02}\":\"1\"")).collect::<Vec<_>>().join(",");
    s.write("package.json", format!("{{\"dependencies\":{{{body}}}}}"));
    let c = card(&s);
    assert_eq!(c.dependencies.len(), 40);
    assert_eq!(c.dependencies[0].name, "dep00");
    assert_eq!(c.dependencies[39].name, "dep39");
}

#[test]
fn lock_files_are_never_read() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nserde = \"1\"\n");
    s.write("package.json", r#"{"dependencies":{"lodash":"4"}}"#);
    let before = card(&s);
    s.write("Cargo.lock", format!("[[package]]\nname = \"lockdep-marker\"\nversion = \"9.9.9\"\n{}", "x".repeat(3 << 20)));
    s.write("package-lock.json", format!("{{\"packages\":{{\"node_modules/lockdep-marker\":{{\"version\":\"9.9.9\"}}}},\"pad\":\"{}\"}}", "x".repeat(3 << 20)));
    let mut after = card(&s);
    // The lock files are only listed by name in the structure; nothing else changes.
    assert_eq!(after.entries, ["Cargo.lock", "Cargo.toml", "package-lock.json", "package.json"]);
    after.entries = before.entries.clone();
    after.entries_total = before.entries_total;
    assert_eq!(before, after);
    assert_eq!(card_text(&before, 2_000), card_text(&after, 2_000));
    assert!(!everything(&after).contains("lockdep-marker"));
}

// ---- 4: commands ----

#[test]
fn package_json_scripts_are_commands_sorted_by_name_and_cut_to_120_characters() {
    let s = Scratch::new("p");
    s.write("package.json", format!(r#"{{"scripts":{{"long":"{}","dev":"vite","build":"tsc -p ."}}}}"#, "a".repeat(200)));
    let c = card(&s);
    assert_eq!(c.commands.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["build", "dev", "long"]);
    assert_eq!(c.commands[0].1, "tsc -p .");
    assert_eq!(c.commands[1].1, "vite");
    assert_eq!(c.commands[2].1.chars().count(), 120);
}

#[test]
fn a_cargo_project_gets_the_two_fixed_commands() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[package]\nname = \"p\"\n");
    assert_eq!(cmds(&card(&s)), [("cargo test", "cargo test"), ("cargo build", "cargo build")]);
}

#[test]
fn a_project_with_both_manifests_has_scripts_and_cargo_commands() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[package]\nname = \"p\"\n");
    s.write("package.json", r#"{"scripts":{"dev":"vite"}}"#);
    let c = card(&s);
    let all = cmds(&c);
    assert!(all.contains(&("dev", "vite")));
    assert!(all.contains(&("cargo test", "cargo test")));
    assert!(all.contains(&("cargo build", "cargo build")));
    assert_eq!(all.len(), 3);
}

#[test]
fn a_node_project_without_scripts_has_no_commands() {
    let s = Scratch::new("p");
    s.write("package.json", r#"{"name":"p"}"#);
    assert!(card(&s).commands.is_empty());
}

#[test]
fn scripts_and_dependencies_with_credentials_are_redacted() {
    let s = Scratch::new("p");
    s.write("package.json", format!(
        r#"{{"scripts":{{"deploy":"curl https://user:pass@host/x","publish":"npm publish {SK_TOKEN}"}},"dependencies":{{"private-lib":"git+https://user:pass@host/repo.git","tokened":"{SK_TOKEN}"}}}}"#));
    let c = card(&s);
    assert_eq!(c.commands.len(), 2);
    assert_eq!(c.dependencies.len(), 2);
    let all = everything(&c);
    assert!(!all.contains("user:pass"), "{all}");
    assert!(!all.contains("sk-abcdefghij"), "{all}");
}

#[test]
fn a_script_is_redacted_before_it_is_cut_so_no_token_fragment_survives() {
    let s = Scratch::new("p");
    s.write("package.json", format!(r#"{{"scripts":{{"x":"{} {SK_TOKEN}"}}}}"#, "a".repeat(110)));
    let c = card(&s);
    assert!(c.commands[0].1.chars().count() <= 120);
    assert!(!c.commands[0].1.contains("sk-"), "{}", c.commands[0].1);
}

// ---- 5: git through the runner ----

fn full_git() -> Fake {
    Fake::offline()
        .with(GIT_BRANCH, 0, "main\n")
        .with(GIT_LOG, 0, &log_out(&[("abc1234", "2026-11-10", "Ana Pérez", "first", &["src/a.rs"]), ("def5678", "2026-11-09", "Luis", "second", &["new.txt"])]))
        .with(GIT_STATUS, 0, " M src/a.rs\n?? new.txt\n")
        .with(GIT_BRANCHES, 0, " dev\n*main\n zeta\n")
}

#[test]
fn git_is_asked_with_exactly_four_command_lines_in_the_folder() {
    let s = Scratch::new("p");
    let fake = full_git();
    let c = card_with(&s, &fake);
    let calls = fake.calls();
    let mut got: Vec<String> = calls.iter().map(|(l, _)| l.clone()).collect();
    got.sort();
    let mut want: Vec<String> = [GIT_BRANCH, GIT_LOG, GIT_STATUS, GIT_BRANCHES].iter().map(|l| l.to_string()).collect();
    want.sort();
    assert_eq!(got, want);
    assert!(calls.iter().all(|(_, cwd)| cwd.as_path() == s.dir()));
    assert_eq!(c.branch.as_deref(), Some("main"));
    assert_eq!(c.commits, ["abc1234 2026-11-10 Ana Pérez · first", "def5678 2026-11-09 Luis · second"]);
    assert_eq!(c.changes, [" M src/a.rs", "?? new.txt"]);
    assert_eq!(c.changed_total, 2);
    assert_eq!(c.recent_files, ["src/a.rs", "new.txt"]);
    assert_eq!(c.branches, ["* main", "dev", "zeta"]);
    assert_eq!(c.branches_total, 3);
}

#[test]
fn branches_put_the_current_one_first_marked_and_are_bounded_redacted_and_optional() {
    let s = Scratch::new("p");
    let many = format!(" b{:02}\n*cur\n{}\n", 0, lines(24, |i| format!(" b{:02}", i + 1)));
    let c = card_with(&s, &Fake::offline().with(GIT_BRANCHES, 0, &many));
    assert_eq!(c.branches.len(), 15);
    assert_eq!(c.branches[0], "* cur");
    assert_eq!(c.branches[1], "b00");
    assert_eq!(c.branches_total, 26);
    let c = card_with(&s, &Fake::offline().with(GIT_BRANCHES, 0, &format!("*feat/{SK_TOKEN}\n {}\n", "é".repeat(300))));
    assert!(!everything(&c).contains("sk-abcdefghij"));
    assert_eq!(c.branches[1].chars().count(), 120);
    for fake in [Fake::offline(), Fake::offline().with(GIT_BRANCHES, 128, "fatal"), Fake::offline().failing(GIT_BRANCHES, "boom")] {
        let c = card_with(&s, &fake);
        assert!(c.branches.is_empty());assert_eq!(c.branches_total, 0);
    }
    // A detached HEAD is listed as it is, still marked as current.
    let c = card_with(&s, &Fake::offline().with(GIT_BRANCHES, 0, "*(HEAD detached at abc1234)\n main\n"));
    assert_eq!(c.branches, ["* (HEAD detached at abc1234)", "main"]);
}

#[test]
fn a_commit_without_metadata_still_counts_and_a_secret_in_the_author_is_masked() {
    let s = Scratch::new("p");
    let out = log_out(&[("abc1234", "2026-11-10", SK_TOKEN, "subject", &[])]);
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, &out));
    assert_eq!(c.commits.len(), 1);
    assert!(!everything(&c).contains("sk-abcdefghij"));
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, "\x01abc1234\x1f\x1f\x1fonly subject\n"));
    assert_eq!(c.commits, ["abc1234 · only subject"]);
}

#[test]
fn a_failed_or_detached_branch_command_gives_no_branch() {
    let s = Scratch::new("p");
    assert_eq!(card_with(&s, &Fake::offline().with(GIT_BRANCH, 1, "")).branch, None);
    assert_eq!(card_with(&s, &Fake::offline().with(GIT_BRANCH, 0, "\n")).branch, None);
    assert_eq!(card_with(&s, &Fake::offline().failing(GIT_BRANCH, "git no está instalado")).branch, None);
}

#[test]
fn at_most_five_commits_each_cut_to_120_characters() {
    let s = Scratch::new("p");
    let seven: Vec<(String, String)> = (0..7).map(|i| (format!("abc123{i}"), format!("subject {i}"))).collect();
    let out = log_out(&seven.iter().map(|(h, sub)| (h.as_str(), "2026-11-10", "Ana", sub.as_str(), &[][..])).collect::<Vec<_>>());
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, &out));
    assert_eq!(c.commits.len(), 5);
    assert_eq!(c.commits[0], "abc1230 2026-11-10 Ana · subject 0");
    assert_eq!(c.commits[4], "abc1234 2026-11-10 Ana · subject 4");

    let long = log_out(&[("abc1234", "2026-11-10", "Ana", &"é".repeat(300), &[])]);
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, &long));
    assert_eq!(c.commits.len(), 1);
    assert_eq!(c.commits[0].chars().count(), 120);
}

#[test]
fn at_most_twenty_changes_but_the_true_total_is_kept() {
    let s = Scratch::new("p");
    let out = format!("{}\n", lines(25, |i| format!(" M file{i}.rs")));
    let c = card_with(&s, &Fake::offline().with(GIT_STATUS, 0, &out));
    assert_eq!(c.changes.len(), 20);
    assert_eq!(c.changed_total, 25);
    // The leading space of the porcelain status column is part of the line.
    assert_eq!(c.changes[0], " M file0.rs");
    assert_eq!(c.changes[19], " M file19.rs");

    let long = format!("?? {}", "d".repeat(300));
    let c = card_with(&s, &Fake::offline().with(GIT_STATUS, 0, &long));
    assert_eq!(c.changes[0].chars().count(), 120);
    assert_eq!(c.changed_total, 1);
}

#[test]
fn recent_files_are_unique_in_order_of_first_appearance_and_at_most_ten() {
    let s = Scratch::new("p");
    let one = |files: &[&str]| log_out(&[("abc1234", "2026-11-10", "Ana", "s", files)]);
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, &log_out(&[
        ("a1", "d", "x", "s", &["a.rs", "b.rs"]), ("a2", "d", "x", "s", &["b.rs", "c.rs"]), ("a3", "d", "x", "s", &["a.rs", "d.rs"])])));
    assert_eq!(c.recent_files, ["a.rs", "b.rs", "c.rs", "d.rs"]);

    let many: Vec<String> = (0..15).map(|i| format!("f{i:02}.rs")).collect();
    let c = card_with(&s, &Fake::offline().with(GIT_LOG, 0, &one(&many.iter().map(String::as_str).collect::<Vec<_>>())));
    assert_eq!(c.recent_files.len(), 10);
    assert_eq!(c.recent_files[0], "f00.rs");
    assert_eq!(c.recent_files[9], "f09.rs");
}

#[test]
fn when_git_fails_the_git_fields_are_empty_and_the_card_is_still_ok() {
    let s = Scratch::new("p");
    s.write("package.json", r#"{"dependencies":{"lodash":"4"}}"#);
    let failing_all = Fake::offline()
        .with(GIT_BRANCH, 128, "fatal").with(GIT_LOG, 128, "fatal").with(GIT_STATUS, 128, "fatal").with(GIT_BRANCHES, 128, "fatal");
    let erroring_all = Fake::offline()
        .failing(GIT_BRANCH, "boom").failing(GIT_LOG, "boom").failing(GIT_STATUS, "boom").failing(GIT_BRANCHES, "boom");
    for fake in [Fake::offline(), failing_all, erroring_all] {
        let c = card_with(&s, &fake);
        assert_eq!(c.branch, None);
        assert!(c.commits.is_empty());
        assert!(c.changes.is_empty());
        assert_eq!(c.changed_total, 0);
        assert!(c.recent_files.is_empty());
        assert_eq!(deps(&c), [("lodash", "4")]);
    }
}

#[test]
fn one_failing_git_command_does_not_hide_the_others() {
    let s = Scratch::new("p");
    let c = card_with(&s, &Fake::offline().with(GIT_BRANCH, 0, "main\n").with(GIT_LOG, 128, "fatal").with(GIT_STATUS, 0, " M a.rs\n"));
    assert_eq!(c.branch.as_deref(), Some("main"));
    assert!(c.commits.is_empty());
    assert_eq!(c.changes, [" M a.rs"]);
    assert!(c.recent_files.is_empty());
}

// ---- 6: README ----

fn readme_of(text: &str) -> String {
    let s = Scratch::new("p");
    s.write("README.md", text);
    card(&s).readme
}

#[test]
fn a_missing_readme_is_empty() {
    let s = Scratch::new("p");
    assert_eq!(card(&s).readme, "");
}

#[test]
fn the_first_section_runs_to_the_next_heading_of_the_same_level() {
    assert_eq!(readme_of("Badge line\n\n# Title\nintro\n## Sub\nsub text\n# Other\nother text\n"), "# Title\nintro\n## Sub\nsub text");
    assert_eq!(readme_of("## A\nx\n## B\ny\n"), "## A\nx");
}

#[test]
fn the_first_section_also_ends_at_a_higher_level_heading() {
    assert_eq!(readme_of("## A\nbody\n### deeper\nd text\n# Top\ntop text\n"), "## A\nbody\n### deeper\nd text");
}

#[test]
fn a_readme_without_headings_gives_its_first_600_characters() {
    assert_eq!(readme_of("plain text only\nsecond line\n"), "plain text only\nsecond line");
    assert_eq!(readme_of(&"x".repeat(1000)).chars().count(), 600);
    assert_eq!(readme_of(&"é".repeat(1000)).chars().count(), 600);
}

#[test]
fn a_long_first_section_is_cut_to_600_characters() {
    let r = readme_of(&format!("# T\n{}", "y".repeat(2000)));
    assert_eq!(r.chars().count(), 600);
    assert!(r.starts_with("# T\ny"));
}

#[test]
fn readme_control_characters_are_removed_and_line_endings_normalised() {
    let r = readme_of("# T\r\nhello\u{1b}[31m world\u{0}\ttabbed\u{7}\r\n## S\r\nz\r\n# Next\r\nn");
    assert!(r.chars().all(|c| !c.is_control() || c == '\n'), "{r:?}");
    assert!(r.contains("hello") && r.contains("world") && r.contains("tabbed"));
    assert!(r.starts_with("# T\nhello"));
    assert!(r.ends_with("## S\nz"));
}

#[test]
fn a_readme_secret_never_appears_in_the_card_or_in_its_text() {
    let s = Scratch::new("p");
    s.write("README.md", format!("# T\nkey {SK_TOKEN}\nsee https://user:pass@host/repo\n"));
    let c = card(&s);
    let all = everything(&c);
    assert!(!all.contains("sk-abcdefghij"), "{all}");
    assert!(!all.contains("user:pass"), "{all}");
    assert!(c.readme.starts_with("# T"));
}

#[test]
fn a_secret_straddling_the_600th_character_leaves_no_fragment() {
    let r = readme_of(&format!("# T\n{} {SK_TOKEN}\n", "a".repeat(585)));
    assert!(r.chars().count() <= 600);
    assert!(!r.contains("sk-"), "{r:?}");
}

// ---- 7: nothing outside the fixed names is read ----

#[test]
fn secret_files_are_never_read_and_git_listing_them_leaks_only_the_names() {
    let s = Scratch::new("p");
    for f in [".env", ".env.local", "server.pem", "id_rsa", "credentials.json", "notes.txt"] {
        s.write(f, format!("MARKER_{f}_8c1f9 password=hunter2"));
    }
    s.write("package.json", r#"{"name":"x","dependencies":{"left-pad":"1"}}"#);
    let fake = Fake::offline().with(GIT_STATUS, 0, "?? .env\n?? .env.local\n?? server.pem\n?? id_rsa\n?? credentials.json\n");
    let c = card_with(&s, &fake);
    assert!(c.changes.iter().any(|l| l == "?? .env"));
    assert_eq!(c.changed_total, 5);
    let all = everything(&c);
    assert!(!all.contains("MARKER_"), "{all}");
    assert!(!all.contains("hunter2"), "{all}");
}

// ---- 8: bounds ----

#[test]
fn files_are_read_only_up_to_256_kib() {
    // README: the heading sits past the cap, so it is never seen.
    let r = readme_of(&format!("{}\n# Late\nlate text", "z".repeat(300 * 1024)));
    assert!(!r.contains("late text") && !r.contains("# Late"));
    assert_eq!(r.chars().count(), 600);

    // A 1 MiB README with a heading first is still a 600-character card.
    assert_eq!(readme_of(&format!("# Big\n{}", "z".repeat(1 << 20))).chars().count(), 600);

    // Cargo.toml: what lies past the cap is not read.
    let s = Scratch::new("p");
    s.write("Cargo.toml", format!("[dependencies]\nearly = \"1\"\n{}late = \"2\"\n", "# pad pad pad\n".repeat(80_000)));
    assert_eq!(deps(&card(&s)), [("early", "1")]);
}

#[test]
fn a_package_json_cut_by_the_cap_is_invalid_json_and_gives_no_dependencies() {
    let s = Scratch::new("p");
    s.write("package.json", format!(r#"{{"dependencies":{{"early":"1"}},"scripts":{{"a":"b"}},"padding":"{}"}}"#, "p".repeat(1 << 20)));
    let c = card(&s);
    assert_eq!(stack(&c), ["node"]);
    assert!(c.dependencies.is_empty());
    assert!(c.commands.is_empty());
}

#[test]
fn invalid_utf8_is_handled_lossily() {
    let s = Scratch::new("p");
    s.write("README.md", b"# T\nhi \xff\xfe there\n".as_slice());
    s.write("package.json", b"{\"dependencies\":{\"a\":\"1\xff\"}}".as_slice());
    s.write("Cargo.toml", b"[dependencies]\nb = \"2\xff\"\n".as_slice());
    let c = card(&s);
    assert!(c.readme.contains("hi") && c.readme.contains("there"));
    assert_eq!(c.dependencies.len(), 2);
}

#[test]
fn invalid_json_or_toml_gives_no_dependencies_and_the_card_is_still_ok() {
    let s = Scratch::new("p");
    s.write("package.json", "{\"dependencies\": [1, 2");
    s.write("Cargo.toml", "\u{1}\u{2} garbage === \n[dependencies\n= = =\n");
    let c = card(&s);
    assert!(c.dependencies.is_empty());
    assert_eq!(stack(&c), ["rust", "node"]);
}

// ---- 9: card_text ----

fn sample() -> ProjectCard {
    ProjectCard {
        path: "C:/work/myproj".into(),
        name: "myproj".into(),
        stack: vec!["rust".into(), "node".into()],
        dependencies: (0..30).map(|i| Dependency { name: format!("dep{i:02}"), version: "1.0".into() }).collect(),
        commands: (0..8).map(|i| (format!("cmd{i}"), format!("run cmd{i} --flag"))).collect(),
        branch: Some("main".into()),
        commits: (0..5).map(|i| format!("abc123{i} COMMIT{i} some subject text")).collect(),
        changes: (0..20).map(|i| format!(" M CHG{i:02}.rs")).collect(),
        changed_total: 20,
        readme: format!("# README_HEAD\n{}", lines(20, |i| format!("readme body line number {i:02}"))),
        recent_files: vec![],
        branches: vec!["* main".into(), "dev".into()],
        branches_total: 2,
        entries: vec!["src/".into(), "Cargo.toml".into()],
        entries_total: 2,
        workspace: vec!["cargo: crates/a".into()],
        source_dirs: vec!["src/: lib.rs".into()],
    }
}

#[test]
fn text_is_ordered_header_changes_commits_commands_dependencies_readme() {
    let t = card_text(&sample(), 100_000);
    let at: Vec<usize> = ["myproj", "CHG00", "COMMIT0", "cmd0", "dep00", "README_HEAD"].iter().map(|m| t.find(m).unwrap_or_else(|| panic!("{m} missing in {t}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}\n{t}");
    assert!(!t.lines().any(|l| l == "…"), "nothing was dropped, so no marker");
}

#[test]
fn text_is_never_longer_than_the_budget_counted_in_characters() {
    let mut wide = sample();
    wide.name = "é".repeat(50);
    wide.commits = (0..5).map(|i| format!("abc123{i} {}", "é".repeat(100))).collect();
    for c in [sample(), wide] {
        for max in [0, 1, 10, 79, 80, 200, 600, 2_000] {
            let t = card_text(&c, max);
            assert!(t.chars().count() <= max, "max {max}: {} chars", t.chars().count());
        }
    }
    assert_eq!(card_text(&sample(), 0), "");
}

#[test]
fn the_header_is_always_there_from_80_characters_up() {
    let c = sample();
    for max in [80, 200, 600, 2_000] {
        let t = card_text(&c, max);
        let first = t.lines().next().unwrap_or("");
        assert!(first.contains("myproj") && first.contains("rust") && first.contains("node") && first.contains("main"), "max {max}: {t}");
    }
    let mut long = sample();
    long.name = "x".repeat(300);
    let t = card_text(&long, 80);
    assert!(t.chars().count() <= 80);
    assert!(t.contains(&"x".repeat(20)));
}

#[test]
fn truncation_is_a_prefix_of_whole_lines_plus_a_final_marker_and_drops_the_readme_first() {
    let c = sample();
    let full = card_text(&c, 100_000);
    let full_lines: Vec<&str> = full.lines().collect();
    let mut shorter_seen = false;
    for max in [80, 100, 150, 200, 300, 450, 600, 900, 1_200, 2_000] {
        let t = card_text(&c, max);
        if t == full { continue; }
        shorter_seen = true;
        let got: Vec<&str> = t.lines().collect();
        assert_eq!(*got.last().unwrap(), "…", "max {max}: {t}");
        assert!(full_lines.starts_with(&got[..got.len() - 1]), "max {max} is not a line prefix:\n{t}");
    }
    assert!(shorter_seen);
    let t = card_text(&c, 600);
    assert!(t.contains("CHG00"));
    assert!(!t.contains("README_HEAD"));
}

#[test]
fn text_has_no_raw_control_characters_other_than_line_breaks() {
    let mut c = sample();
    c.name = "my\u{1b}proj".into();
    c.commits = vec!["abc\u{7} sub\r".into()];
    c.changes = vec!["?? a\u{1b}[2J.rs".into()];
    c.readme = "# T\r\nbody\ttab\u{0}\nmore".into();
    let t = card_text(&c, 2_000);
    assert!(t.chars().all(|ch| !ch.is_control() || ch == '\n'), "{t:?}");
    assert!(t.contains("body") && t.contains("sub") && t.contains("more"));
}

#[test]
fn an_empty_folder_still_has_a_header() {
    let s = Scratch::new("emptyproj");
    let t = card_text(&card(&s), 600);
    assert!(t.contains("emptyproj"));
    assert!(!t.lines().any(|l| l == "…"));
}

// ---- 10: determinism ----

#[test]
fn same_inputs_give_the_same_card_and_the_same_text() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nserde = \"1\"\nanyhow = \"1\"\n");
    s.write("package.json", r#"{"scripts":{"b":"x","a":"y"},"dependencies":{"zod":"3","react":"18"}}"#);
    s.write("README.md", "# T\nhello\n");
    let fake = full_git();
    let (a, b) = (card_with(&s, &fake), card_with(&s, &fake));
    assert_eq!(a, b);
    for max in [0, 200, 600, 2_000] { assert_eq!(card_text(&a, max), card_text(&b, max)); }
}

// ---- 11: corrections after the independent verification ----

fn symlink_file(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    { std::os::windows::fs::symlink_file(target, link) }
    #[cfg(unix)]
    { std::os::unix::fs::symlink(target, link) }
}

#[test]
fn a_symlinked_readme_or_manifest_pointing_outside_is_not_followed() {
    let outside = Scratch::new("outside");
    outside.write("secret.txt", "# T\nOUTSIDE_MARKER");
    outside.write("pkg.json", r#"{"dependencies":{"outside-marker":"1"}}"#);
    let s = Scratch::new("p");
    // Creating a symlink may need a privilege this machine lacks (Windows without developer mode): skip then.
    if symlink_file(&outside.dir().join("secret.txt"), &s.dir().join("README.md")).is_err() { return; }
    symlink_file(&outside.dir().join("pkg.json"), &s.dir().join("package.json")).unwrap();
    let all = everything(&card(&s));
    assert!(!all.contains("OUTSIDE_MARKER"), "{all}");
    assert!(!all.contains("outside-marker"), "{all}");
}

#[test]
fn directories_named_like_manifests_are_ignored() {
    let s = Scratch::new("p");
    for d in ["README.md", "package.json", "Cargo.toml", "tsconfig.json", "go.mod"] {
        std::fs::create_dir_all(s.dir().join(d)).unwrap();
    }
    let c = card(&s);
    assert!(c.stack.is_empty(), "{:?}", c.stack);
    assert_eq!(c.readme, "");
    assert!(c.dependencies.is_empty());
}

#[test]
fn secrets_in_git_output_never_reach_the_card_or_its_text() {
    let s = Scratch::new("p");
    let fake = Fake::offline()
        .with(GIT_BRANCH, 0, &format!("feat/{SK_TOKEN}\n"))
        .with(GIT_LOG, 0, &log_out(&[("abc1234", "2026-11-10", "Ana", &format!("deploy {SK_TOKEN} via https://user:pass@host/x"), &[format!("{SK_TOKEN}.txt").as_str()])]))
        .with(GIT_STATUS, 0, &format!("?? {SK_TOKEN}.txt\n"));
    let c = card_with(&s, &fake);
    assert!(c.branch.is_some() && c.commits.len() == 1 && c.changes.len() == 1 && c.recent_files.len() == 1);
    let all = everything(&c);
    assert!(!all.contains("sk-abcdefghij"), "{all}");
    assert!(!all.contains("user:pass"), "{all}");
}

#[test]
fn a_secret_in_the_folder_name_is_redacted_in_name_path_and_text() {
    let s = Scratch::new(SK_TOKEN);
    let c = card(&s);
    assert!(!c.name.contains("sk-abcdefghij"), "name: {}", c.name);
    assert!(!c.path.contains("sk-abcdefghij"), "path: {}", c.path);
    let all = everything(&c);
    assert!(!all.contains("sk-abcdefghij"), "{all}");
}

#[test]
fn text_lists_path_and_recent_files_between_commits_and_commands() {
    let mut c = sample();
    c.recent_files = vec!["RECENT0.rs".into()];
    let t = card_text(&c, 100_000);
    let at: Vec<usize> = ["Path:", "CHG00", "COMMIT0", "RECENT0.rs", "cmd0"].iter().map(|m| t.find(m).unwrap_or_else(|| panic!("{m} missing in {t}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}\n{t}");
}

#[test]
fn a_multiline_inline_table_does_not_create_dependencies() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nfoo = { version = \"1\", features = [\n \"a\",\n \"b=c\",\n] }\nbar = \"2\"\n");
    assert_eq!(deps(&card(&s)), [("bar", "2"), ("foo", "1")]);

    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nbaz = {\n  version = \"3\",\n  path = \"../x\",\n}\n");
    assert_eq!(deps(&card(&s)), [("baz", "3")]);
}

// ---- third verification round: double masking, junctions, unclosed values ----

/// A secret is masked once, not twice (`key=[redacted]` must not become `key=[[redacted]]`).
#[test]
fn a_masked_secret_is_not_wrapped_in_double_brackets() {
    let s = Scratch::new("p");
    let fake = Fake::offline().with(GIT_LOG, 0, &log_out(&[("abc1234", "2026-11-10", "Ana", "set password=hunter2Secret9 now", &[])]));
    let c = card_with(&s, &fake);
    assert!(!everything(&c).contains("[[redacted"), "{:?}", c.commits);
    assert!(!everything(&c).contains("hunter2Secret9"));
}

/// A junction (Windows) named like a manifest is never read; file symlinks need a privilege this machine lacks.
#[cfg(windows)]
#[test]
fn a_junction_named_like_a_manifest_is_not_read() {
    let outside = Scratch::new("outside");
    outside.write("x.txt", "# T\nOUTSIDE_MARKER");
    let s = Scratch::new("p");
    let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J")
        .arg(s.dir().join("README.md")).arg(outside.dir()).output().unwrap();
    assert!(made.status.success(), "the junction could not be created");
    assert_eq!(card(&s).readme, "");
}

/// An unclosed value stops at the next table header, and what follows still counts.
#[test]
fn an_unclosed_multiline_value_stops_at_the_next_table_header() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[dependencies]\nfoo = {\n[[bin]]\nname = \"x\"\n[dev-dependencies]\nbar = \"1\"\n");
    assert_eq!(deps(&card(&s)), [("bar", "1"), ("foo", "*")]);
}

// ---- 12: branches, structure and architecture (S2) ----

fn tree(s: &Scratch, dirs: &[&str], files: &[&str]) {
    for d in dirs { std::fs::create_dir_all(s.dir().join(d)).unwrap(); }
    for f in files { s.write(f, "MARKER_BODY password=hunter2"); }
}

#[test]
fn structure_lists_top_level_entries_dirs_first_without_noise_secrets_or_content() {
    let s = Scratch::new("p");
    tree(&s, &["src", "docs", ".github", "node_modules", "target", ".git", ".claude", ".ssh", "dist"], &["Cargo.toml", "LICENSE", "notes.txt", ".env", "id_rsa", "server.pem"]);
    let c = card(&s);
    assert_eq!(c.entries, [".github/", "docs/", "src/", "Cargo.toml", "LICENSE", "notes.txt"]);
    assert_eq!(c.entries_total, 6);
    let all = everything(&c);
    for hidden in ["node_modules", "target", ".git/", ".claude", ".ssh", ".env", "id_rsa", "server.pem", "MARKER_BODY", "hunter2"] {
        assert!(!all.contains(hidden), "{hidden} leaked: {all}");
    }
}

#[test]
fn structure_is_bounded_to_thirty_entries_with_the_true_total_and_never_walks_deep() {
    let s = Scratch::new("p");
    let names: Vec<String> = (0..40).map(|i| format!("f{i:02}.txt")).collect();
    tree(&s, &[], &names.iter().map(String::as_str).collect::<Vec<_>>());
    std::fs::create_dir_all(s.dir().join("deep/a/b/c")).unwrap();
    s.write("deep/a/b/c/hidden_leaf.txt", "x");
    let c = card(&s);
    assert_eq!(c.entries.len(), 30);
    assert_eq!(c.entries_total, 41);
    assert_eq!(c.entries[0], "deep/");
    assert!(!everything(&c).contains("hidden_leaf"));
}

#[test]
fn structure_entries_are_redacted_and_links_are_not_listed() {
    let s = Scratch::new("p");
    tree(&s, &[format!("{SK_TOKEN}-dir").as_str()], &[]);
    let outside = Scratch::new("outside");
    let link = s.dir().join("linked.txt");
    outside.write("t.txt", "x");
    if symlink_file(&outside.dir().join("t.txt"), &link).is_ok() {
        assert!(!card(&s).entries.iter().any(|e| e == "linked.txt"));
    }
    let all = everything(&card(&s));
    assert!(!all.contains("sk-abcdefghij"), "{all}");
}

#[test]
fn a_cargo_workspace_a_package_workspace_and_a_tauri_backend_are_detected_from_a_fixed_read() {
    let s = Scratch::new("p");
    s.write("Cargo.toml", "[package]\nname = \"x\"\n\n[workspace]\nmembers = [\n  \"crates/a\", # first\n  \"crates/b\",\n]\n[dependencies]\nserde = \"1\"\n");
    s.write("package.json", r#"{"workspaces":["packages/*","apps/web"]}"#);
    tree(&s, &["src-tauri"], &[]);
    let c = card(&s);
    assert_eq!(c.workspace, ["cargo: crates/a", "cargo: crates/b", "npm: packages/*", "npm: apps/web", "tauri: src-tauri"]);
    assert_eq!(deps(&c), [("serde", "1")], "the workspace table adds no dependencies");

    let s = Scratch::new("p");
    s.write("package.json", r#"{"workspaces":{"packages":["libs/*"]}}"#);
    s.write("Cargo.toml", "[workspace]\nmembers = [\"one\", \"two\"]\n");
    assert_eq!(card(&s).workspace, ["cargo: one", "cargo: two", "npm: libs/*"]);

    let s = Scratch::new("p");
    s.write("package.json", r#"{"workspaces":"nope"}"#);
    s.write("Cargo.toml", "[workspace\nmembers = [");
    assert!(card(&s).workspace.is_empty());
}

#[test]
fn workspace_members_are_bounded_and_redacted() {
    let s = Scratch::new("p");
    let many = (0..30).map(|i| format!("\"m{i:02}\"")).collect::<Vec<_>>().join(", ");
    s.write("Cargo.toml", format!("[workspace]\nmembers = [{many}, \"{SK_TOKEN}\"]\n"));
    let c = card(&s);
    assert_eq!(c.workspace.len(), 15);
    assert_eq!(c.workspace[0], "cargo: m00");
    s.write("Cargo.toml", format!("[workspace]\nmembers = [\"{SK_TOKEN}\"]\n"));
    assert!(!everything(&card(&s)).contains("sk-abcdefghij"));
}

#[test]
fn source_dirs_name_the_main_folders_and_their_children_one_level_deep() {
    let s = Scratch::new("p");
    tree(&s, &["src/aether", "src/tui", "src/credential_parser.ts", "src/Reports", "src-tauri/src/engine", "src-tauri/target", "crates", "node_modules/x"],
        &["src/history.rs", "src/main.rs", "src/.env", "src/id_rsa", "src/credentials.ts"]);
    let c = card(&s);
    assert_eq!(c.source_dirs, ["src/: aether/, tui/, history.rs, main.rs", "src-tauri/src/: engine/", "crates/"]);
    assert!(!everything(&c).contains("id_rsa"));

    let s = Scratch::new("p");
    tree(&s, &["src"], &[]);
    let names: Vec<String> = (0..20).map(|i| format!("m{i:02}.rs")).collect();
    for n in &names { s.write(&format!("src/{n}"), "x"); }
    let row = card(&s).source_dirs[0].clone();
    assert_eq!(row.matches(".rs").count(), 12, "{row}");
    assert!(row.chars().count() <= 120);
}

#[test]
fn a_bare_or_missing_folder_has_no_structure_rows_and_the_card_is_still_ok() {
    let s = Scratch::new("emptyproj");
    let c = card(&s);
    assert!(c.entries.is_empty() && c.workspace.is_empty() && c.source_dirs.is_empty());
    assert_eq!(c.entries_total, 0);
}

#[test]
fn text_shows_branches_structure_workspace_and_source_after_commits_and_before_recent_files() {
    let mut c = sample();
    c.recent_files = vec!["RECENT0.rs".into()];
    let t = card_text(&c, 100_000);
    for needle in ["Branches (2):", "* main", "Structure (2 top-level):", "Workspace:", "cargo: crates/a", "Source:", "src/: lib.rs"] {
        assert!(t.contains(needle), "{needle} missing in {t}");
    }
    let at: Vec<usize> = ["COMMIT0", "Branches", "Structure", "Workspace", "Source:", "RECENT0.rs", "cmd0"].iter().map(|m| t.find(m).unwrap_or_else(|| panic!("{m} missing in {t}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}\n{t}");
    let mut bare = sample();
    bare.branches.clear(); bare.entries.clear(); bare.workspace.clear(); bare.source_dirs.clear();
    let t = card_text(&bare, 100_000);
    assert!(!t.contains("Branches") && !t.contains("Structure") && !t.contains("Workspace") && !t.contains("Source:"));
}

#[test]
fn the_full_card_with_every_new_field_still_fits_the_budget_in_whole_lines() {
    let mut c = sample();
    c.branches = (0..15).map(|i| format!("branch-{i:02}")).collect();
    c.entries = (0..30).map(|i| format!("{}{i:02}/", "d".repeat(40))).collect();
    c.workspace = (0..15).map(|i| format!("cargo: crates/{}{i}", "w".repeat(80))).collect();
    c.source_dirs = (0..10).map(|i| format!("src{i}/: {}", "s".repeat(100))).collect();
    for max in [200, 600, 2_000, 6_000] {
        let t = card_text(&c, max);
        assert!(t.chars().count() <= max, "max {max}: {}", t.chars().count());
        assert!(t.lines().next().unwrap().contains("myproj"));
    }
    let t = card_text(&c, 6_000);
    assert!(t.contains("CHG00") && t.contains("COMMIT0"), "high-priority rows survive: {t}");
}
