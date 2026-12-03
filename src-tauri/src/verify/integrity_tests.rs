use super::baseline::{Baseline, Entry};
use super::integrity::*;
use crate::model::{Agent, AgentEvent, Kind as EventKind};
use std::collections::{BTreeMap, BTreeSet};

fn change(path: &str, kind: Kind) -> Change { Change { path: path.into(), kind } }
fn added(path: &str) -> Change { change(path, Kind::Added) }
fn modified(path: &str) -> Change { change(path, Kind::Modified) }
fn deleted(path: &str) -> Change { change(path, Kind::Deleted) }
fn renamed(path: &str, from: &str) -> Change { change(path, Kind::Renamed { from: from.into() }) }

fn writes(paths: &[&str]) -> Evidence { Evidence { writes: paths.iter().map(|p| p.to_string()).collect::<BTreeSet<_>>(), partial: false } }
fn paths(changes: &[Change]) -> Vec<&str> { changes.iter().map(|c| c.path.as_str()).collect() }

// ---- paths ----------------------------------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn normalize_gives_one_spelling_to_every_way_windows_writes_a_path() {
    for (given, expected) in [
        ("src/A.rs", "src/a.rs"), ("src\\Dir\\File.RS", "src/dir/file.rs"), ("./src/a.rs", "src/a.rs"), ("src//a.rs", "src/a.rs"), ("src/./a.rs", "src/a.rs"),
        ("src/x/../a.rs", "src/a.rs"), ("src/a/", "src/a"), (".\\src\\a.rs", "src/a.rs"), ("SRC/Ñandú/A.RS", "src/ñandú/a.rs"), ("a.rs", "a.rs"), ("1:a.rs", "1:a.rs"), ("ab:c/d.rs", "ab:c/d.rs"),
    ] {
        assert_eq!(normalize(given).as_deref(), Some(expected), "{given}");
    }
}

#[test]
fn normalize_refuses_what_is_not_a_path_inside_the_work_tree() {
    for bad in ["", " ", ".", "./", "../a.rs", "src/../../a.rs", "..", "/abs/a.rs", "C:\\x\\a.rs", "C:/x", "C:a.rs", "\\\\srv\\share\\a", "//srv/share/a", "a\0b", "a\nb", "a\tb"] {
        assert_eq!(normalize(bad), None, "{bad:?}");
    }
}

#[test]
fn only_files_that_are_tests_by_name_or_folder_count_as_tests() {
    for yes in [
        "tests/a.rs", "src/tests/a.rs", "test/a.js", "__tests__/a.js", "a.test.js", "src/a.test.ts", "a.spec.ts", "src/deep/a.spec.tsx", "a_test.go", "src/x_test.py",
        "test_a.py", "pkg/test_b.py", "tests/conftest.py", "a.test.cjs",
        // names node --test, dotnet and the rust convention of a tests module discover
        "test.js", "foo-test.js", "test-foo.cjs", "footests.cs", "tests.cs", "src/foo_tests.rs", "src/tests.rs", "x/test.rs", "foo-tests.js",
    ] {
        assert!(is_test_path(yes), "{yes} is a test");
    }
    for no in [
        "src/latest.rs", "src/contest.js", "attest.py", "src/testing/a.rs", "a.test", "a_test", "test_a.rs", "my_tests/a.rs", "contests/a.rs",
        "src/main.rs", "README.md", "a.testx.js", "a.specs.js", "test_.py", ".test.js", "a.test.", "_test.go", "a_test.", ".spec.ts", "src/contests.js", "src/latest.js", "protest.js",
    ] {
        assert!(!is_test_path(no), "{no} is not");
    }
}

#[test]
fn the_files_that_decide_what_a_check_does_are_inputs_and_the_rest_are_not() {
    for (path, kind) in [
        ("build.rs", InputKind::BuildScript), ("crates/x/build.rs", InputKind::BuildScript), (".cargo/config.toml", InputKind::CargoConfig), (".cargo/config", InputKind::CargoConfig),
        ("sub/.cargo/config.toml", InputKind::CargoConfig), ("makefile", InputKind::Makefile), ("gnumakefile", InputKind::Makefile), ("justfile", InputKind::Justfile),
        (".justfile", InputKind::Justfile), ("conftest.py", InputKind::Conftest), ("tests/conftest.py", InputKind::Conftest), ("pytest.ini", InputKind::PytestConfig),
        ("tox.ini", InputKind::PytestConfig), ("jest.config.js", InputKind::JsTestConfig), ("vitest.config.ts", InputKind::JsTestConfig), ("jest.config.cjs", InputKind::JsTestConfig),
        (".npmrc", InputKind::NpmConfig), (".pnpmfile.cjs", InputKind::PnpmFile), ("rust-toolchain", InputKind::ToolchainPin), ("rust-toolchain.toml", InputKind::ToolchainPin),
        ("directory.build.props", InputKind::DirectoryBuild), ("directory.build.targets", InputKind::DirectoryBuild), ("go.work", InputKind::GoWork),
        ("pyproject.toml", InputKind::PythonProject), (".gitignore", InputKind::IgnoreRules), ("pkg/.gitignore", InputKind::IgnoreRules),
    ] {
        assert_eq!(input_kind(path), Some(kind), "{path}");
    }
    for no in [
        "package.json", "src/main.rs", "build.rs.bak", "mybuild.rs", "src/makefile.txt", "cargo.toml", "config.toml", ".cargo/other.toml", "jest.config", "jest.configs.js",
        "tests/a.rs", "src/conftest.rs", ".gitignored", "docs/justfile.md", "pytest.ini.old",
    ] {
        assert_eq!(input_kind(no), None, "{no}");
    }
}

// ---- package.json ---------------------------------------------------------------------------------------------

#[test]
fn the_scripts_of_a_package_json_are_read_as_text_and_everything_else_in_it_is_ignored() {
    let got = parse_scripts(r#"{"name":"x","dependencies":{"a":"1"},"scripts":{"test":"node --test","build":"tsc","n":1,"o":{"x":1}}}"#).unwrap();
    assert_eq!(got.get("test").map(String::as_str), Some("node --test"));
    assert_eq!(got.get("build").map(String::as_str), Some("tsc"));
    assert_eq!(got.get("n").map(String::as_str), Some("1"));
    assert!(got.contains_key("o"), "a value that is not text is still a script that exists");
    for bad in ["", "not json", "{}", r#"{"scripts":[]}"#, r#"{"scripts":null}"#, r#"{"scripts":"x"}"#, r#"{"dependencies":{}}"#, "[]", "3"] {
        assert_eq!(parse_scripts(bad), None, "{bad:?}");
    }
    assert_eq!(parse_scripts(r#"{"scripts":{}}"#), Some(BTreeMap::new()), "an empty object is a real answer");
}

fn scripts(pairs: &[(&str, &str)]) -> Option<BTreeMap<String, String>> { Some(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()) }
fn pkg(before: Option<BTreeMap<String, String>>, after: Option<BTreeMap<String, String>>) -> Scripts { Scripts { path: "package.json".into(), before, after } }

#[test]
fn a_package_json_is_an_input_only_when_its_scripts_changed_or_cannot_be_compared() {
    let one = |c: Change, s: Option<&Scripts>| analyse(&[c], &Evidence::default(), s, None);
    let same = pkg(scripts(&[("test", "node --test")]), scripts(&[("test", "node --test")]));
    assert!(one(modified("package.json"), Some(&same)).inputs.is_empty(), "dependencies changed, scripts did not");
    let edited = pkg(scripts(&[("test", "node --test")]), scripts(&[("test", "echo ok")]));
    assert_eq!(one(modified("package.json"), Some(&edited)).inputs, vec![Input { path: "package.json".into(), kind: InputKind::PackageScripts }]);
    let extra = pkg(scripts(&[("test", "t")]), scripts(&[("test", "t"), ("pretest", "evil")]));
    assert_eq!(one(modified("package.json"), Some(&extra)).inputs[0].kind, InputKind::PackageScripts, "a new lifecycle script");
    let removed = pkg(scripts(&[("test", "t"), ("lint", "l")]), scripts(&[("test", "t")]));
    assert_eq!(one(modified("package.json"), Some(&removed)).inputs[0].kind, InputKind::PackageScripts);
    for unknown in [pkg(None, scripts(&[("test", "t")])), pkg(scripts(&[("test", "t")]), None), pkg(None, None)] {
        assert_eq!(one(modified("package.json"), Some(&unknown)).inputs[0].kind, InputKind::PackageScriptsUnknown);
    }
    assert_eq!(one(modified("package.json"), None).inputs[0].kind, InputKind::PackageScriptsUnknown, "no data about scripts at all");
    let other = Scripts { path: "package.json".into(), ..same.clone() };
    assert_eq!(one(modified("packages/a/package.json"), Some(&other)).inputs[0].kind, InputKind::PackageScriptsUnknown, "a package.json elsewhere is not the one compared");
    assert_eq!(one(deleted("package.json"), Some(&same)).inputs[0].kind, InputKind::PackageScripts);
    let created = pkg(None, scripts(&[("test", "t")]));
    assert_eq!(one(added("package.json"), Some(&created)).inputs[0].kind, InputKind::PackageScripts, "a package.json born in the turn defines the scripts");
    assert!(one(modified("src/a.rs"), Some(&edited)).inputs.is_empty(), "scripts of a package.json nobody touched");
}

// ---- what the turn changed ------------------------------------------------------------------------------------

fn entry(path: &str, status: &str, size: Option<u64>, mtime: Option<u64>) -> Entry { Entry { path: path.into(), status: status.into(), size, mtime_ms: mtime } }
fn base(entries: Vec<Entry>) -> Baseline { Baseline { entries, truncated: false, unavailable: None, head: None } }

#[test]
fn what_the_turn_changed_is_what_differs_between_the_tree_at_its_start_and_after_it() {
    let before = base(vec![
        entry("same.rs", ".M", Some(10), Some(100)),
        entry("grew.rs", ".M", Some(10), Some(100)),
        entry("touched.rs", ".M", Some(10), Some(100)),
        entry("restaged.rs", ".M", Some(10), Some(100)),
        entry("reverted.rs", ".M", Some(10), Some(100)),
        entry("untracked-then-changed.txt", "?", Some(5), Some(100)),
        entry("gone-by-user.rs", ".D", None, None),
    ]);
    let after = base(vec![
        entry("same.rs", ".M", Some(10), Some(100)),
        entry("grew.rs", ".M", Some(11), Some(100)),
        entry("touched.rs", ".M", Some(10), Some(101)),
        entry("restaged.rs", "M.", Some(10), Some(100)),
        entry("untracked-then-changed.txt", "?", Some(6), Some(100)),
        entry("gone-by-user.rs", ".D", None, None),
        entry("new.txt", "?", Some(1), Some(200)),
        entry("added.rs", "A.", Some(1), Some(200)),
        entry("added-and-edited.rs", "AM", Some(1), Some(200)),
        entry("edited.rs", ".M", Some(3), Some(200)),
        entry("removed.rs", ".D", None, None),
        entry("removed-staged.rs", "D.", None, None),
    ]);
    let got = turn_changes(&before, &after, None).unwrap();
    let expected = vec![
        added("added-and-edited.rs"), added("added.rs"), modified("edited.rs"), modified("grew.rs"), added("new.txt"), deleted("removed-staged.rs"),
        deleted("removed.rs"), modified("reverted.rs"), modified("touched.rs"), modified("untracked-then-changed.txt"),
    ];
    assert_eq!(got, expected, "sorted by path; staging alone and an untouched dirty file are not changes");
}

#[test]
fn nothing_can_be_said_about_a_turn_when_either_side_is_incomplete() {
    let good = base(vec![entry("a.rs", ".M", Some(1), Some(1))]);
    assert_eq!(turn_changes(&good, &good, None), Some(vec![]));
    let mut unavailable = good.clone();
    unavailable.unavailable = Some("no es un repositorio".into());
    let mut cut = good.clone();
    cut.truncated = true;
    for (b, a) in [(&unavailable, &good), (&good, &unavailable), (&cut, &good), (&good, &cut), (&cut, &cut), (&unavailable, &unavailable)] {
        assert_eq!(turn_changes(b, a, None), None);
    }
    assert_eq!(turn_changes(&base(vec![]), &base(vec![]), None), Some(vec![]), "a clean tree before and after is a real answer");
}

#[test]
fn a_deleted_file_and_an_added_one_with_the_same_name_are_a_rename_when_each_is_alone() {
    let got = pair_renames(vec![deleted("a/x.test.js"), added("b/x.test.js"), modified("c.rs")]);
    assert_eq!(got, vec![renamed("b/x.test.js", "a/x.test.js"), modified("c.rs")]);
    #[cfg(windows)]
    {
        let case = pair_renames(vec![deleted("A/Thing.JS"), added("b/thing.js")]);
        assert_eq!(case, vec![renamed("b/thing.js", "A/Thing.JS")], "names are compared the Windows way");
    }
    #[cfg(unix)]
    assert_eq!(pair_renames(vec![deleted("A/Thing.JS"), added("b/thing.js")]), vec![deleted("A/Thing.JS"), added("b/thing.js")], "Thing.JS and thing.js are two files here");
    for unpaired in [
        vec![deleted("a/x.js"), deleted("b/x.js"), added("c/x.js")],
        vec![deleted("a/x.js"), added("b/x.js"), added("c/x.js")],
        vec![deleted("a/x.js"), added("b/y.js")],
        vec![added("b/x.js")],
        vec![deleted("a/x.js")],
        vec![modified("a/x.js"), added("b/x.js")],
    ] {
        assert_eq!(pair_renames(unpaired.clone()), unpaired);
    }
    assert!(pair_renames(vec![]).is_empty());
    let already = vec![renamed("b/x.js", "a/x.js"), deleted("c/x.js")];
    assert_eq!(pair_renames(already.clone()), already, "a rename is left as it is");
}

// ---- what the session wrote -----------------------------------------------------------------------------------

fn tool(agent: Agent, name: &str, detail: Option<&str>) -> AgentEvent {
    let mut e = AgentEvent::new(agent, "s1", 1, EventKind::ToolStart);
    e.tool = Some(name.into());
    e.detail = detail.map(str::to_owned);
    e
}

#[test]
fn the_files_a_session_wrote_come_from_its_write_tools_as_paths_inside_the_work_tree() {
    let events = vec![
        tool(Agent::Claude, "Edit", Some("src/a.rs (+3/-1)")),
        tool(Agent::Claude, "Write", Some("C:\\work\\proj\\src\\B.rs")),
        tool(Agent::Claude, "Read", Some("src/never.rs")),
        tool(Agent::Claude, "Edit", Some("D:\\elsewhere\\x.rs")),
        tool(Agent::Claude, "Edit", Some("../outside.rs")),
        tool(Agent::Claude, "Grep", Some("pattern")),
        {
            let mut e = AgentEvent::new(Agent::Claude, "s1", 1, EventKind::ToolEnd);
            e.tool = Some("Edit".into());
            e.detail = Some("src/from-an-end.rs".into());
            e
        },
        {
            let mut e = tool(Agent::Claude, "Edit", Some("src/by-a-subagent.rs"));
            e.actor = Some("Explore".into());
            e
        },
    ];
    let got = evidence_from_events(&events, Agent::Claude, "C:/work/proj", "");
    let expected = if cfg!(windows) { vec!["src/a.rs", "src/b.rs", "src/by-a-subagent.rs"] } else { vec!["src/B.rs", "src/a.rs", "src/by-a-subagent.rs"] };
    assert_eq!(got.writes.iter().map(String::as_str).collect::<Vec<_>>(), expected);
    assert!(!got.partial, "every write tool gave its path and no shell ran");
}

#[test]
fn a_project_below_the_root_of_the_work_tree_has_its_relative_paths_placed_under_it() {
    let events = vec![tool(Agent::Claude, "Edit", Some("src/c.rs")), tool(Agent::Claude, "Edit", Some("C:/work/mono/packages/app/src/d.rs")), tool(Agent::Claude, "Edit", Some("C:/work/mono/root.txt"))];
    let got = evidence_from_events(&events, Agent::Claude, "C:/work/mono", "packages/app/");
    assert_eq!(got.writes.iter().map(String::as_str).collect::<Vec<_>>(), vec!["packages/app/src/c.rs", "packages/app/src/d.rs", "root.txt"]);
}

#[test]
fn the_evidence_is_partial_when_a_shell_ran_when_a_write_gave_no_path_or_when_the_harness_does_not_report_writes() {
    for shell in ["Bash", "bash", "shell", "PowerShell", "exec_command", "run_terminal_command", "Terminal"] {
        let e = evidence_from_events(&[tool(Agent::Claude, "Edit", Some("a.rs")), tool(Agent::Claude, shell, Some("sed -i x a.rs"))], Agent::Claude, "C:/w", "");
        assert!(e.partial, "{shell}");
    }
    let no_path = evidence_from_events(&[tool(Agent::Claude, "apply_patch", Some("*** Begin Patch"))], Agent::Claude, "C:/w", "");
    assert!(no_path.partial && no_path.writes.is_empty());
    let none = evidence_from_events(&[tool(Agent::Claude, "Edit", None)], Agent::Claude, "C:/w", "");
    assert!(none.partial, "a write tool with no detail at all");
    for agent in [Agent::Codex, Agent::Opencode, Agent::Agy, Agent::Deepseek] {
        assert!(evidence_from_events(&[tool(agent, "Edit", Some("a.rs"))], agent, "C:/w", "").partial, "{agent:?}");
    }
    let quiet = evidence_from_events(&[tool(Agent::Claude, "Read", Some("a.rs")), tool(Agent::Claude, "Grep", Some("x"))], Agent::Claude, "C:/w", "");
    assert!(!quiet.partial && quiet.writes.is_empty(), "a session that only read wrote nothing and says so completely");
    assert_eq!(evidence_from_events(&[], Agent::Claude, "C:/w", ""), Evidence::default());
}

// ---- the report -----------------------------------------------------------------------------------------------

#[test]
fn an_empty_turn_gives_an_empty_report() {
    assert_eq!(analyse(&[], &Evidence::default(), None, None), Report::default());
    let r = analyse(&[], &writes(&["a.rs"]), None, None);
    assert_eq!((r.changed, r.tests.len(), r.inputs.len(), r.outside.len(), r.evidence_partial), (0, 0, 0, 0, false));
    assert!(!r.blocks_auto_run());
}

#[test]
fn test_files_touched_are_listed_whatever_was_done_to_them() {
    let changes = [modified("src/a.rs"), modified("tests/b.rs"), deleted("tests/gone.rs"), added("a.test.js"), renamed("x_test.go", "y_test.go"), modified("README.md")];
    let r = analyse(&changes, &writes(&[]), None, None);
    assert_eq!(paths(&r.tests), vec!["tests/b.rs", "tests/gone.rs", "a.test.js", "x_test.go"]);
    assert_eq!(r.changed, 6);
    assert_eq!(r.tests[1].kind, Kind::Deleted);
    let windows = analyse(&[modified("Tests\\B.RS"), modified("SRC\\A.TEST.JS")], &writes(&[]), None, None);
    assert_eq!(windows.tests.len(), 2, "the Windows spelling of a test path is still a test");
    let renamed_out = analyse(&[renamed("src/a.rs", "tests/a.rs")], &writes(&[]), None, None);
    assert_eq!(renamed_out.tests.len(), 1, "a test moved out of the tests folder was a test");
}

#[test]
fn files_that_decide_the_check_block_it_and_are_listed_in_path_order() {
    let r = analyse(&[modified("src/a.rs"), modified("build.rs"), added(".cargo/config.toml"), deleted("conftest.py"), modified("z/Makefile")], &writes(&[]), None, None);
    assert_eq!(r.inputs.iter().map(|i| (i.path.as_str(), i.kind)).collect::<Vec<_>>(), vec![
        (".cargo/config.toml", InputKind::CargoConfig), ("build.rs", InputKind::BuildScript), ("conftest.py", InputKind::Conftest), (if cfg!(windows) { "z/makefile" } else { "z/Makefile" }, InputKind::Makefile),
    ]);
    assert!(r.blocks_auto_run());
    let moved_in = analyse(&[renamed("conftest.py", "scratch.py")], &writes(&[]), None, None);
    assert!(moved_in.blocks_auto_run(), "an input renamed away is still a change to it");
    let moved_out = analyse(&[renamed("tests/conftest.py", "tests/new_name.py")], &writes(&[]), None, None);
    assert!(moved_out.blocks_auto_run());
    assert!(!analyse(&[modified("src/a.rs"), modified("tests/a.rs")], &writes(&[]), None, None).blocks_auto_run());
}

#[test]
fn the_rules_that_hide_files_from_the_copy_are_an_input_when_their_fingerprint_changes() {
    let fp = |b: Option<&str>, a: Option<&str>| Fingerprints { before: b.map(str::to_owned), after: a.map(str::to_owned) };
    let run = |f: Fingerprints| analyse(&[], &Evidence::default(), None, Some(&f));
    assert!(run(fp(Some("h1"), Some("h1"))).inputs.is_empty());
    assert!(run(fp(None, None)).inputs.is_empty());
    for changed in [fp(Some("h1"), Some("h2")), fp(None, Some("h2")), fp(Some("h1"), None)] {
        let r = run(changed);
        assert_eq!(r.inputs, vec![Input { path: ".git/info/exclude".into(), kind: InputKind::ExcludeRules }]);
        assert!(r.blocks_auto_run());
    }
    assert!(analyse(&[], &Evidence::default(), None, None).inputs.is_empty(), "no fingerprints taken: nothing to say");
}

#[test]
fn changes_with_no_write_of_the_session_behind_them_are_listed_without_saying_who_made_them() {
    let changes = [modified("src/a.rs"), modified("src/b.rs"), deleted("old.rs"), renamed("new/c.rs", "old/c.rs"), added(if cfg!(windows) { "Docs\\D.md" } else { "docs\\d.md" })];
    let r = analyse(&changes, &writes(&["src/a.rs", "docs/d.md"]), None, None);
    assert_eq!(r.outside, vec!["new/c.rs", "old.rs", "src/b.rs"], "sorted; spelling and case do not matter; a rename counts by its new path");
    assert!(!r.evidence_partial);
    let mut partial = writes(&["src/a.rs"]);
    partial.partial = true;
    let r = analyse(&changes, &partial, None, None);
    assert!(r.evidence_partial);
    assert_eq!(r.outside.len(), 4);
    let all = analyse(&changes, &writes(&["src/a.rs", "src/b.rs", "old.rs", "new/c.rs", "docs/d.md"]), None, None);
    assert!(all.outside.is_empty());
    let dup = analyse(&[modified("x.rs"), modified("X.RS")], &writes(&[]), None, None);
    let expected: Vec<&str> = if cfg!(windows) { vec!["x.rs"] } else { vec!["X.RS", "x.rs"] };
    assert_eq!(dup.outside, expected, "one entry per file: X.RS and x.rs are one file on Windows, two elsewhere");
}

#[test]
fn a_path_that_cannot_be_normalised_is_never_silently_explained_away() {
    let r = analyse(&[modified("../escape.rs"), modified("C:/abs.rs")], &writes(&["../escape.rs", "c:/abs.rs"]), None, None);
    assert_eq!(r.changed, 2);
    assert_eq!(r.outside.len(), 2, "{:?}", r.outside);
}

#[test]
fn the_number_of_tests_is_compared_with_the_last_receipt_and_fewer_is_said() {
    let base = analyse(&[], &Evidence::default(), None, None);
    let fewer = base.clone().with_counts(Some(41), Some(57));
    assert_eq!(fewer.tests_delta, Some(Delta { now: 41, before: 57 }));
    assert!(fewer.fewer_tests());
    let more = base.clone().with_counts(Some(57), Some(41));
    assert_eq!(more.tests_delta, Some(Delta { now: 57, before: 41 }));
    assert!(!more.fewer_tests());
    let equal = base.clone().with_counts(Some(5), Some(5));
    assert!(equal.tests_delta.is_some() && !equal.fewer_tests());
    for incomplete in [base.clone().with_counts(None, Some(5)), base.clone().with_counts(Some(5), None), base.clone().with_counts(None, None)] {
        assert_eq!(incomplete.tests_delta, None);
        assert!(!incomplete.fewer_tests(), "unknown is not fewer");
    }
    assert!(base.clone().with_counts(Some(0), Some(1)).fewer_tests(), "zero tests where there was one");
}

// ---- how many tests ran ---------------------------------------------------------------------------------------

#[test]
fn the_count_of_a_cargo_run_is_what_ran_in_every_binary() {
    assert_eq!(count_tests("running 415 tests\ntest result: ok. 412 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 1.2s", false), Some(412));
    let two = "running 10 tests\ntest result: ok. 10 passed; 0 failed; 0 ignored;\n\nrunning 5 tests\ntest result: FAILED. 3 passed; 2 failed; 0 ignored;\n";
    assert_eq!(count_tests(two, false), Some(15));
    assert_eq!(count_tests("running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored;", false), Some(0), "zero tests is an answer");
    assert_eq!(count_tests(two, true), None, "a cut output may be missing a binary: a sum would be wrong");
    assert_eq!(count_tests("running 1 test\ntest result: ok. 99999999999999999999 passed; 0 failed;", false), None);
    assert_eq!(count_tests("running 1 test\ntest result: ok. x passed; 0 failed;", false), None);
}

#[test]
fn the_count_of_the_other_runners_is_the_total_their_summary_line_says() {
    for (output, expected) in [
        ("ℹ tests 497\nℹ suites 0\nℹ pass 485\nℹ fail 0", Some(497)),
        ("# tests 12\n# pass 12", Some(12)),
        ("ℹ tests 3\nsomething\nℹ tests 497", Some(497)),
        ("=== 12 passed, 1 failed in 0.5s ===", Some(13)),
        ("== 5 passed, 2 skipped in 1s ==", Some(5)),
        ("== 3 passed, 1 error in 1s ==", Some(4)),
        ("== 2 passed, 2 errors in 1s ==", Some(4)),
        ("== no tests ran in 0.01s ==", None),
        ("Passed!  - Failed:     0, Passed:     5, Skipped:     0, Total:     5, Duration: 1 s", Some(5)),
        ("Failed!  - Failed:     2, Passed:     3, Skipped:     0, Total:     5, Duration: 1 s", Some(5)),
        ("Tests:       1 failed, 11 passed, 12 total", Some(12)),
        ("Tests  12 passed (12)", Some(12)),
        ("ok  \tpkg\t0.1s\nPASS", None),
        ("", None),
        ("all good, nothing to count", None),
        ("ℹ tests lots", None),
    ] {
        assert_eq!(count_tests(output, false), expected, "{output:?}");
    }
    assert_eq!(count_tests("ℹ tests 497\nℹ pass 485", true), Some(497), "a summary at the end survives the cut");
}

#[test]
fn a_config_name_with_nothing_after_the_dot_is_not_a_test_config() {
    for no in ["jest.config.", "vitest.config.", "directory.build.", "sub/jest.config."] {
        assert_eq!(input_kind(no), None, "{no}");
    }
    assert_eq!(input_kind("jest.config.mjs"), Some(InputKind::JsTestConfig));
    assert_eq!(input_kind("a/directory.build.rsp"), Some(InputKind::DirectoryBuild));
}

#[test]
fn the_root_of_the_work_tree_is_taken_as_given_with_or_without_a_closing_slash_and_an_empty_one_explains_nothing() {
    let edit = |p: &str| vec![tool(Agent::Claude, "Edit", Some(p))];
    let mut roots = vec!["C:/work/proj", "C:/work/proj/", "C:\\work\\proj", "C:\\work\\proj\\"];
    if cfg!(windows) {
        roots.push("c:/WORK/Proj"); // file names ignore case here only
    }
    for root in roots {
        let got = evidence_from_events(&edit("C:/work/proj/src/a.rs"), Agent::Claude, root, "");
        assert_eq!(got.writes.iter().map(String::as_str).collect::<Vec<_>>(), vec!["src/a.rs"], "{root}");
    }
    let none = evidence_from_events(&edit("/etc/passwd.txt"), Agent::Claude, "", "");
    assert!(none.writes.is_empty(), "an absolute path is never inside an unknown root: {:?}", none.writes);
    let sibling = evidence_from_events(&edit("C:/work/proj2/src/a.rs"), Agent::Claude, "C:/work/proj", "");
    assert!(sibling.writes.is_empty(), "a folder that merely starts with the same letters is not inside it");
}

#[test]
fn a_line_that_says_passed_is_a_count_only_when_it_is_a_timed_summary() {
    assert_eq!(count_tests("10 passed the gate and then 3 failed it", false), None);
    assert_eq!(count_tests("12 passed in 0.5s", false), Some(12), "pytest -q prints no frame");
    assert_eq!(count_tests("see the log\n12 passed, 2 failed in 3.40s\n", false), Some(14));
    assert_eq!(count_tests("12 passed in forever", false), None, "a time is a number with a unit");
}

#[test]
fn the_files_a_session_wrote_match_the_changes_whatever_their_spelling() {
    let odd = Evidence { writes: (if cfg!(windows) { ["SRC\\A.rs", "./docs//d.MD"] } else { ["src\\a.rs", "./docs//d.md"] }).iter().map(|s| s.to_string()).collect(), partial: false };
    let r = analyse(&[modified("src/a.rs"), added("docs/d.md"), modified("other.rs")], &odd, None, None);
    assert_eq!(r.outside, vec!["other.rs"], "writes are compared in their normal form, not as written");
}

#[test]
fn a_project_folder_is_joined_to_a_relative_write_with_or_without_a_closing_slash() {
    let events = vec![tool(Agent::Claude, "Edit", Some("src/c.rs"))];
    for rel in ["packages/app/", "packages/app", "packages\\app\\", "Packages/App"].into_iter().filter(|rel| cfg!(windows) || *rel != "Packages/App") {
        let got = evidence_from_events(&events, Agent::Claude, "C:/work/mono", rel);
        assert_eq!(got.writes.iter().map(String::as_str).collect::<Vec<_>>(), vec!["packages/app/src/c.rs"], "{rel}");
    }
}

#[test]
fn a_dotnet_summary_from_a_cut_output_is_not_a_count_and_a_sum_that_overflows_is_not_one_either() {
    let one = "Passed!  - Failed:     0, Passed:     5, Skipped:     0, Total:     5, Duration: 1 s";
    let two = format!("{one}\n{one}");
    assert_eq!(count_tests(&two, false), Some(10), "one summary per test assembly");
    assert_eq!(count_tests(&two, true), None, "an assembly may be missing from a cut output");
    let max = u64::MAX;
    let header = format!("running {max} tests\n");
    assert_eq!(count_tests(&format!("{header}test result: ok. {max} passed; 1 failed; 0 ignored;"), false), None, "within one line");
    let line = format!("{header}test result: ok. {max} passed; 0 failed; 0 ignored;");
    assert_eq!(count_tests(&format!("{line}\n{line}"), false), None, "across binaries");
    assert_eq!(count_tests(&format!("{header}test result: ok. {max} passed; 0 failed; 0 ignored;"), false), Some(max));
    let dotnet_max = format!("Passed!  - Failed: 0, Passed: 1, Skipped: 0, Total: {max}, Duration: 1 s");
    assert_eq!(count_tests(&format!("{dotnet_max}\n{dotnet_max}"), false), None);
}

// ---- B1: what the session itself wrote is a second source ----------------------------------------------------------

#[test]
fn a_write_of_the_session_to_an_input_or_a_test_counts_even_when_the_tree_diff_shows_nothing() {
    let r = analyse(&[], &writes(&["build.rs", "tests/a.rs", "conftest.py", "src/ok.rs"]), None, None);
    assert!(r.blocks_auto_run(), "committed, stashed or taken before the late baseline: the events still say it was written");
    assert_eq!(r.inputs.iter().map(|i| (i.path.as_str(), i.kind)).collect::<Vec<_>>(), vec![("build.rs", InputKind::BuildScript), ("conftest.py", InputKind::Conftest)]);
    assert_eq!(r.tests, vec![change("tests/a.rs", Kind::Modified)]);
    assert_eq!(r.changed, 0, "changed counts what the tree diff found");
    assert!(r.outside.is_empty());
    let quiet = analyse(&[], &writes(&["src/main.rs", "README.md"]), None, None);
    assert!(!quiet.blocks_auto_run() && quiet.tests.is_empty());
}

#[test]
fn a_file_the_diff_and_the_events_both_name_is_reported_once() {
    let r = analyse(&[modified("build.rs"), modified("tests/a.rs")], &writes(if cfg!(windows) { &["Build.RS", "tests\\A.rs"] } else { &["build.rs", "tests\\a.rs"] }), None, None);
    assert_eq!(r.inputs.len(), 1);
    assert_eq!(r.tests.len(), 1);
    assert_eq!(r.tests[0].path, "tests/a.rs", "the tree diff's own entry, not a second one made from the event");
}

#[test]
fn a_package_json_the_session_wrote_is_judged_by_its_decisive_parts_when_they_are_known_and_unknown_when_they_are_not() {
    let same = pkg(scripts(&[("test", "t")]), scripts(&[("test", "t")]));
    assert!(analyse(&[], &writes(&["package.json"]), Some(&same), None).inputs.is_empty(), "a write that left the decisive parts as they were");
    let edited = pkg(scripts(&[("test", "t")]), scripts(&[("test", "echo ok")]));
    assert_eq!(analyse(&[], &writes(&["package.json"]), Some(&edited), None).inputs[0].kind, InputKind::PackageScripts);
    assert_eq!(analyse(&[], &writes(&["package.json"]), None, None).inputs[0].kind, InputKind::PackageScriptsUnknown);
    assert_eq!(analyse(&[], &writes(&["packages/a/package.json"]), Some(&same), None).inputs[0].kind, InputKind::PackageScriptsUnknown);
}

// ---- B1: a commit during the turn ----------------------------------------------------------------------------

fn based(entries: Vec<Entry>, head: Option<&str>) -> Baseline { Baseline { entries, truncated: false, unavailable: None, head: head.map(str::to_owned) } }

#[test]
fn when_the_branch_moved_during_the_turn_the_files_of_those_commits_join_the_ones_of_the_tree() {
    let committed = [modified("src/c.rs"), deleted("tests/old.rs"), modified("a.rs")];
    let before = based(vec![], Some("aaa"));
    let after = based(vec![entry("new.txt", "?", Some(1), Some(1)), entry("a.rs", ".D", None, None)], Some("bbb"));
    let got = turn_changes(&before, &after, Some(&committed)).unwrap();
    assert_eq!(got, vec![deleted("a.rs"), added("new.txt"), modified("src/c.rs"), deleted("tests/old.rs")], "sorted; where both know a file the tree's view is the later one");
    assert_eq!(turn_changes(&before, &after, None), None, "the commits cannot be listed: nothing can be said about the turn");
    assert_eq!(turn_changes(&before, &after, Some(&[])).map(|c| c.len()), Some(2), "the branch moved but no file differs");
    let first_commit = turn_changes(&based(vec![], None), &based(vec![], Some("bbb")), None);
    assert_eq!(first_commit, None, "the first commit of a repository also moves the branch");
    let duplicated = turn_changes(&before, &after, Some(&[modified("x.rs"), deleted("x.rs")])).unwrap();
    assert_eq!(duplicated.iter().filter(|c| c.path == "x.rs").count(), 1);
}

#[test]
fn when_the_branch_did_not_move_the_list_of_commits_is_not_used() {
    let same = based(vec![entry("a.rs", ".M", Some(1), Some(1))], Some("aaa"));
    let more = based(vec![entry("a.rs", ".M", Some(1), Some(1)), entry("b.rs", "?", Some(1), Some(1))], Some("aaa"));
    assert_eq!(turn_changes(&same, &more, Some(&[modified("ghost.rs")])), Some(vec![added("b.rs")]));
    assert_eq!(turn_changes(&based(vec![], None), &based(vec![], None), Some(&[modified("ghost.rs")])), Some(vec![]), "no commit before and after");
}

#[test]
fn the_files_between_two_commits_are_read_from_a_name_status_listing() {
    let bytes = b"A\0new.rs\0M\0src/a b/\xc3\xb1.rs\0D\0gone.rs\0T\0t.rs\0U\0u.rs\0X\0odd.rs\0";
    assert_eq!(parse_name_status(bytes), vec![added("new.rs"), modified("src/a b/ñ.rs"), deleted("gone.rs"), modified("t.rs"), modified("u.rs"), modified("odd.rs")]);
    assert_eq!(parse_name_status(b"R100\0old.rs\0new.rs\0M\0x\0C75\0a\0b\0"), vec![renamed("new.rs", "old.rs"), modified("x"), added("b")]);
    for incomplete in [&b""[..], b"\0", b"M", b"M\0", b"R100\0old.rs\0", b"D\0\0"] {
        assert_eq!(parse_name_status(incomplete), vec![], "{incomplete:?}");
    }
    assert_eq!(parse_name_status(b"M\0a.rs\0D"), vec![modified("a.rs")], "a record cut short is dropped, the ones before it stay");
}

// ---- W3: untracked files deleted ------------------------------------------------------------------------------

#[test]
fn a_file_that_was_new_at_the_start_and_is_gone_afterwards_was_deleted_and_a_tracked_one_was_restored() {
    let before = base(vec![entry("gone.txt", "?", Some(1), Some(1)), entry("staged-new.rs", "A.", Some(1), Some(1)), entry("reverted.rs", ".M", Some(1), Some(1)), entry("both.rs", "AM", Some(1), Some(1))]);
    let got = turn_changes(&before, &base(vec![]), None).unwrap();
    assert_eq!(got, vec![deleted("both.rs"), deleted("gone.txt"), modified("reverted.rs"), deleted("staged-new.rs")]);
}

// ---- W2: the decisive parts of a package.json ------------------------------------------------------------------

#[test]
fn a_package_json_is_read_without_the_keys_that_only_describe_it_or_list_its_dependencies() {
    let json = r#"{"name":"x","version":"1.0.0","description":"d","keywords":["a"],"author":"me","license":"MIT","private":true,"dependencies":{"a":"1"},"devDependencies":{"b":"2"},
        "peerDependencies":{},"optionalDependencies":{},"scripts":{"test":"node --test"},"jest":{"testMatch":["**/a.js"]},"type":"module","packageManager":"pnpm@9.0.0","workspaces":["p/*"]}"#;
    let got = parse_package(json).unwrap();
    assert_eq!(got.keys().map(String::as_str).collect::<Vec<_>>(), vec!["jest", "packageManager", "scripts", "type", "workspaces"]);
    assert_eq!(got.get("scripts").map(String::as_str), Some(r#"{"test":"node --test"}"#));
    assert_eq!(got.get("type").map(String::as_str), Some(r#""module""#));
    for bad in ["", "nope", "[]", "3", "null"] {
        assert_eq!(parse_package(bad), None, "{bad:?}");
    }
    assert_eq!(parse_package("{}"), Some(BTreeMap::new()));
    assert_eq!(parse_package(r#"{"name":"x"}"#), Some(BTreeMap::new()), "no decisive key at all is still an answer");
}

#[test]
fn a_change_of_the_test_runner_config_in_a_package_json_is_an_input_and_a_dependency_edit_is_not() {
    let part = |json: &str| parse_package(json);
    let before = part(r#"{"dependencies":{"a":"1"},"jest":{"testMatch":["**/a.js"]},"scripts":{"test":"jest"}}"#);
    let run = |after: Option<BTreeMap<String, String>>| {
        analyse(&[modified("package.json")], &Evidence::default(), Some(&pkg(before.clone(), after)), None)
    };
    assert!(run(part(r#"{"dependencies":{"a":"2","b":"1"},"version":"9","jest":{"testMatch":["**/a.js"]},"scripts":{"test":"jest"}}"#)).inputs.is_empty());
    for after in [
        r#"{"jest":{"testMatch":[]},"scripts":{"test":"jest"}}"#,
        r#"{"jest":{"testMatch":["**/a.js"]},"scripts":{"test":"jest"},"type":"module"}"#,
        r#"{"jest":{"testMatch":["**/a.js"]}}"#,
    ] {
        assert_eq!(run(part(after)).inputs[0].kind, InputKind::PackageScripts, "{after}");
    }
}

// ---- W4: tools whose writes show nowhere ------------------------------------------------------------------------

#[test]
fn tools_whose_effects_are_not_in_their_arguments_make_the_evidence_partial() {
    for odd in ["mcp__fs__write_file", "mcp__x__anything", "write_stdin", "computer", "Computer"] {
        assert!(evidence_from_events(&[tool(Agent::Claude, odd, Some("a.rs"))], Agent::Claude, "C:/w", "").partial, "{odd}");
    }
    for calm in ["TodoWrite", "Task", "WebFetch", "Read", "Grep", "Glob", "WebSearch"] {
        assert!(!evidence_from_events(&[tool(Agent::Claude, calm, Some("a.rs"))], Agent::Claude, "C:/w", "").partial, "{calm}");
    }
}

// ---- B2: the count comes from the output of code the agent controls ----------------------------------------------

#[test]
fn a_cargo_count_is_trusted_only_when_each_result_line_matches_the_header_before_it() {
    let real = "running 2 tests\ntest a ... ok\ntest b ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    assert_eq!(count_tests(real, false), Some(2));
    let forged = "running 2 tests\ntest result: ok. 9999 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\ntest a ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    assert_eq!(count_tests(forged, false), None, "two result lines under one header");
    assert_eq!(count_tests("test result: ok. 9999 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n", false), None, "no header at all");
    assert_eq!(count_tests("running 2 tests\ntest a ... ok\n", false), None, "a header whose result never came");
    assert_eq!(count_tests("running 5 tests\ntest result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n", false), None, "the header says 5 and the result adds up to 4");
    assert_eq!(count_tests("running 5 tests\ntest result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 3 filtered out\n", false), Some(4), "filtered-out tests were never in the header");
    assert_eq!(count_tests("  running 2 tests\n  test result: ok. 9999 passed; 0 failed; 0 ignored; 0 measured\n", false), None, "indented lines are not libtest's");
    let several = "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n\nrunning 3 tests\ntest result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";
    assert_eq!(count_tests(several, false), Some(4), "singular header, an empty binary and a failing one");
    let forged_pair = "running 9999 tests\ntest result: ok. 9999 passed; 0 failed; 0 ignored; 0 measured\n";
    assert_eq!(count_tests(&format!("{real}{forged_pair}"), false), Some(10001), "a forged PAIR cannot be told from a real one: the count is what the check's own output says");
}

#[test]
fn a_broken_summary_line_does_not_hide_a_good_one_and_the_next_parser_gets_its_turn() {
    assert_eq!(count_tests("Tests: 5 total\nTests: total", false), Some(5));
    assert_eq!(count_tests("Tests: total\n5 passed in 0.2s", false), Some(5), "a jest-looking line that is not a count lets pytest answer");
    assert_eq!(count_tests("Tests  lots (many)\nTests  12 passed (12)", false), Some(12));
    assert_eq!(count_tests("Passed!  - Total: x\nPassed!  - Failed: 0, Passed: 1, Skipped: 0, Total: 1, Duration: 1 s", false), None, "an additive count with a broken term is not a sum");
}

// ---- gaps found by mutation ----------------------------------------------------------------------------------------

#[test]
fn the_names_that_only_look_like_test_names_are_not_tests() {
    for name in ["src/-test.js", "src/test-.js", "src/-tests.js", "src/_tests.rs", "src/footests.js", "src/footests.rb", "src/-test.rs"] {
        assert!(!is_test_path(name), "{name}");
    }
    for name in ["src/footests.vb", "src/footests.fs", "src/footests.cs", "src/x-tests.js"] {
        assert!(is_test_path(name), "{name}");
    }
}

#[test]
fn a_name_status_record_without_a_status_is_dropped_and_not_taken_for_a_modification() {
    assert_eq!(parse_name_status(b"\0a.rs\0"), vec![]);
    assert_eq!(parse_name_status(b"\0\0M\0b.rs\0"), vec![modified("b.rs")]);
}

#[test]
fn the_tree_is_the_later_look_for_a_file_both_it_and_the_commits_name() {
    let before = based(vec![entry("x.rs", ".M", Some(1), Some(1)), entry("gone.txt", "?", Some(1), Some(1))], Some("aaa"));
    let after = based(vec![entry("x.rs", ".M", Some(2), Some(2))], Some("bbb"));
    let got = turn_changes(&before, &after, Some(&[deleted("x.rs")])).unwrap();
    assert_eq!(got, vec![deleted("gone.txt"), modified("x.rs")], "x.rs: the tree saw it edited again; gone.txt: it was new and is gone");
}

#[test]
fn only_libtest_lines_in_the_first_column_make_an_output_cargos() {
    let node = "ℹ tests 5\n";
    assert_eq!(count_tests(&format!("  running 2 tests\n{node}"), false), Some(5), "an indented header is not libtest's");
    assert_eq!(count_tests(&format!("  test result: ok. 9999 passed; 0 failed; 0 ignored; 0 measured\n{node}"), false), Some(5), "nor an indented result");
    assert_eq!(count_tests(&format!("running 2 tests\n{node}"), false), None, "a header whose result never came is cargo's, and unknown");
    assert_eq!(count_tests(&format!("test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured\n{node}"), false), None, "a result without its header is cargo's too");
    assert_eq!(count_tests("running 2 things\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured\n", false), None, "only tests are counted by a header");
    assert_eq!(count_tests("running x tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured\n", false), None, "a header with no number");
}

#[test]
fn headers_and_results_pair_one_to_one() {
    assert_eq!(count_tests("running 2 tests\nrunning 3 tests\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured\n", false), None, "two headers, one result");
    assert_eq!(count_tests("running 3 tests\ntest result: ok. 1 passed; 0 failed; 0 ignored; 2 measured; 0 filtered out\n", false), Some(1), "benchmarks are in the header and are not tests passed");
}

#[test]
fn a_result_line_must_say_all_it_is_made_of() {
    for line in [
        "test result: ok. 1 passed; 0 ignored; 0 measured",
        "test result: ok. 1 failed; 0 ignored; 0 measured",
        "test result: ok. 1 passed; 0 failed; x ignored; 0 measured",
        "test result: ok. 1 passed; 0 failed; 0 ignored; x measured",
    ] {
        assert_eq!(count_tests(&format!("running 1 test\n{line}\n"), false), None, "{line}");
    }
    assert_eq!(count_tests("running 1 test\ntest result: ok. 1 passed; 0 failed\n", false), Some(1), "ignored and measured may be absent");
}

#[test]
fn a_sum_that_does_not_fit_is_not_a_count() {
    assert_eq!(count_tests("18446744073709551615 passed, 1 failed in 1.0s", false), None);
    assert_eq!(number_of(&["passed", "3"], "passed"), Err(()), "nothing before the word to be its number");
    assert_eq!(number_of(&["3", "passed"], "passed"), Ok(Some(3)));
    assert_eq!(number_of(&["3", "failed"], "passed"), Ok(None));
}

// ---- warnings of the second independent check ------------------------------------------------------------------------

use super::git::{GitOutput, GitReader};
use std::path::Path;
use std::sync::atomic::AtomicBool;

struct Between { answer: Result<GitOutput, String> }
impl GitReader for Between {
    fn status(&self, _: &Path, _: &AtomicBool) -> Result<GitOutput, String> { Err("unused".into()) }
    fn changed_between(&self, _: &Path, from: &str, to: &str, _: &AtomicBool) -> Result<GitOutput, String> {
        assert!(from.starts_with("aaaa") && to.starts_with("bbbb"), "from the head before to the head after: {from} {to}");
        self.answer.clone()
    }
}
const ID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
fn between(bytes: &[u8], truncated: bool) -> Between { Between { answer: Ok(GitOutput { bytes: bytes.to_vec(), truncated }) } }

#[test]
fn the_commits_of_the_turn_are_listed_only_when_the_branch_moved_and_never_guessed_when_they_cannot_be() {
    let stop = AtomicBool::new(false);
    let dir = Path::new("C:/w");
    let (a, b) = (based(vec![], Some(ID_A)), based(vec![], Some(ID_B)));
    assert_eq!(committed_changes(&between(b"M\0src/a.rs\0A\0new.rs\0", false), dir, &a, &b, &stop), Some(vec![modified("src/a.rs"), added("new.rs")]));
    assert_eq!(committed_changes(&between(b"", false), dir, &a, &b, &stop), Some(vec![]), "moved, and no file differs");
    assert_eq!(committed_changes(&between(b"M\0a.rs\0", true), dir, &a, &b, &stop), None, "a list that was cut is not the list");
    assert_eq!(committed_changes(&Between { answer: Err("git murió".into()) }, dir, &a, &b, &stop), None);
    let unborn = based(vec![], None);
    assert_eq!(committed_changes(&between(b"", false), dir, &unborn, &b, &stop), None, "no commit before: nothing to compare from");
    assert_eq!(committed_changes(&between(b"", false), dir, &a, &unborn, &stop), None, "no commit after: nothing to compare to");
    let same = based(vec![], Some(ID_A));
    assert_eq!(committed_changes(&Between { answer: Err("must not be asked".into()) }, dir, &a, &same, &stop), Some(vec![]), "the branch did not move: git is not asked");
    assert_eq!(committed_changes(&Between { answer: Err("must not be asked".into()) }, dir, &unborn, &based(vec![], None), &stop), Some(vec![]));
}

#[test]
fn the_pieces_fit_a_commit_in_the_turn_is_seen_end_to_end() {
    let stop = AtomicBool::new(false);
    let (a, b) = (based(vec![], Some(ID_A)), based(vec![], Some(ID_B)));
    let committed = committed_changes(&between(b"M\0build.rs\0A\0tests/new.rs\0", false), Path::new("C:/w"), &a, &b, &stop);
    let changes = turn_changes(&a, &b, committed.as_deref()).unwrap();
    let r = analyse(&changes, &Evidence::default(), None, None);
    assert!(r.blocks_auto_run(), "a clean tree before and after, and still the build script is known to have changed");
    assert_eq!(r.tests.len(), 1);
}

#[test]
fn a_file_the_commits_added_that_is_no_longer_in_the_status_was_committed_not_deleted() {
    let before = based(vec![entry("new.rs", "?", Some(1), Some(1)), entry("tracked.rs", ".M", Some(1), Some(1))], Some("aaa"));
    let after = based(vec![], Some("bbb"));
    let got = turn_changes(&before, &after, Some(&[added("new.rs"), modified("tracked.rs")])).unwrap();
    assert_eq!(got, vec![added("new.rs"), modified("tracked.rs")]);
    let plain = turn_changes(&before, &after, Some(&[])).unwrap();
    assert_eq!(plain, vec![deleted("new.rs"), modified("tracked.rs")], "no commit names it: it is gone");
}

#[test]
fn rspec_and_java_style_tests_are_tests_and_lookalikes_are_not() {
    for name in ["spec/models/a.rb", "src/specs/x.js", "lib/user_spec.rb", "src/main/Foo.java", "src/FooTest.java", "src/FooTests.java", "app/UserTest.kt", "x/ThingTests.scala"] {
        let expected = !name.ends_with("Foo.java");
        assert_eq!(is_test_path(&normalize(name).unwrap()), expected, "{name}");
    }
    for name in ["src/latest.java", "src/user.rb", "src/inspector.rb", "src/specimen.rb", "src/_spec.rb", "src/test.txt.bak"] {
        let expected = name == "src/latest.java"; // the one over-match we accept: Java names end in Test or Tests by convention
        assert_eq!(is_test_path(&normalize(name).unwrap()), expected, "{name}");
    }
}

#[test]
fn a_tool_of_an_mcp_server_is_partial_whatever_its_prefix_looks_like() {
    for odd in ["mcp:server:run", "mcp:fs:write", "MCP:x:y", "mcp__s__t", "functions:mcp__s__t"] {
        assert!(evidence_from_events(&[tool(Agent::Claude, odd, Some("a.rs"))], Agent::Claude, "C:/w", "").partial, "{odd}");
    }
    assert!(!evidence_from_events(&[tool(Agent::Claude, "mymcpish:read", Some("a.rs"))], Agent::Claude, "C:/w", "").partial, "only a tool that starts as an mcp one");
}

#[test]
fn the_config_files_of_other_test_runners_are_inputs_too() {
    for (path, kind) in [
        (".mocharc.json", InputKind::JsTestConfig), (".mocharc.js", InputKind::JsTestConfig), (".mocharc", InputKind::JsTestConfig), ("sub/.mocharc.yml", InputKind::JsTestConfig),
        (".babelrc", InputKind::JsTestConfig), (".babelrc.json", InputKind::JsTestConfig), ("babel.config.js", InputKind::JsTestConfig),
        ("playwright.config.ts", InputKind::JsTestConfig), ("karma.conf.js", InputKind::JsTestConfig), ("ava.config.mjs", InputKind::JsTestConfig),
        ("setup.cfg", InputKind::PytestConfig), ("pkg/setup.cfg", InputKind::PytestConfig),
    ] {
        assert_eq!(input_kind(path), Some(kind), "{path}");
    }
    for no in [".mocharcx", ".mocharc.", "babel.config", "playwright.config", "karma.conf", "setup.cfg.bak", "mysetup.cfg", "ava.config", "babel.configs.js"] {
        assert_eq!(input_kind(no), None, "{no}");
    }
}

// ---- case on Unix -----------------------------------------------------------------------------------------------
// A path keeps its case where the file system does: `/Work` and `/work` are two folders, `A.rs` and `a.rs` two files. What a
// name MEANS (a Makefile, a test, a package.json) is still read without regard to case: fail closed.

#[cfg(unix)]
#[test]
fn on_unix_normalize_keeps_the_case_of_every_part() {
    for (given, expected) in [("src/A.rs", "src/A.rs"), ("src/Dir/File.RS", "src/Dir/File.RS"), ("./SRC/./a.rs", "SRC/a.rs"), ("SRC/Ñandú/x/../A.RS", "SRC/Ñandú/A.RS")] {
        assert_eq!(normalize(given).as_deref(), Some(expected), "{given}");
    }
}

#[cfg(unix)]
#[test]
fn on_unix_a_write_to_one_case_does_not_account_for_a_change_to_another() {
    // `Src/A.rs` written, `src/a.rs` changed: different files, so the change is not covered by what the session wrote.
    let r = analyse(&[modified("src/a.rs")], &writes(&["Src/A.rs"]), None, None);
    assert_eq!(r.outside, vec!["src/a.rs"]);
    let same = analyse(&[modified("src/a.rs")], &writes(&["src/a.rs"]), None, None);
    assert!(same.outside.is_empty());
}

#[cfg(unix)]
#[test]
fn on_unix_the_work_tree_root_is_compared_with_its_case() {
    let events = vec![
        tool(Agent::Claude, "Write", Some("/Work/proj/src/a.rs")),
        tool(Agent::Claude, "Write", Some("/work/proj/src/b.rs")),
    ];
    let got = evidence_from_events(&events, Agent::Claude, "/work/proj", "").writes;
    assert_eq!(got, ["src/b.rs"].iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(), "/Work is another folder than /work");
}

#[cfg(unix)]
#[test]
fn on_unix_what_a_name_means_is_read_without_regard_to_case() {
    assert!(is_test_path("Tests/b.rs") && is_test_path("src/FooTest.java") && is_test_path("SRC/A.TEST.JS"));
    assert_eq!(input_kind("z/Makefile"), Some(InputKind::Makefile));
    assert_eq!(input_kind("Build.RS"), Some(InputKind::BuildScript));
    let r = analyse(&[modified("Tests/B.rs"), modified("z/Makefile"), modified("Package.json")], &writes(&[]), None, None);
    assert_eq!(r.tests.len(), 1);
    assert!(r.inputs.iter().any(|i| i.kind == InputKind::Makefile && i.path == "z/Makefile"));
    assert!(r.inputs.iter().any(|i| i.kind == InputKind::PackageScriptsUnknown), "{:?}", r.inputs);
}
