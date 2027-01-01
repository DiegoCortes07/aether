use super::*;
use crate::terminal::console::{AgentRun, PROGRAM_SHELL};
use crate::terminal::protocol::{SessionInfo, PROGRAM_TEST_SHELL};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn ctx_in_place() -> GateContext {
    GateContext::new("C:/work/demo", Tier::InPlace)
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("aether_edit_{name}_{}_{}", std::process::id(), nanos));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn reasons_have_exact_codes_and_messages() {
    let cases = [
        (Reason::Budget, "budget"),
        (Reason::Category, "category"),
        (Reason::LiveAgent, "live_agent"),
        (Reason::VerificationFailed, "verification_failed"),
        (Reason::UserAsked, "user_asked"),
        (Reason::SwitchOff, "switch_off"),
        (Reason::ReadOnlyHost, "read_only_host"),
        (Reason::ProjectNotAllowed, "project_not_allowed"),
        (Reason::NotGit, "not_git"),
        (Reason::NoConversation, "no_conversation"),
        (Reason::Path, "path"),
        (Reason::Secret, "secret"),
        (Reason::Binary, "binary"),
        (Reason::DirtyTree, "dirty_tree"),
        (Reason::Guarded, "needs_naming"),
        (Reason::GitFailed, "git_failed"),
        (Reason::NoMatch, "no_match"),
        (Reason::AmbiguousMatch, "ambiguous_match"),
        (Reason::NoChange, "no_change"),
        (Reason::ChangedSinceProposal, "changed_since_proposal"),
        (Reason::DiffTooLarge, "diff_too_large"),
    ];
    assert_eq!(cases.len(), 21);
    for (reason, expected) in cases {
        assert_eq!(reason.code(), expected);
        assert!(!reason.message().is_empty(), "empty message for {expected}");
    }
}

#[test]
fn evaluate_ceiling_all_five_t0_reasons_and_in_place() {
    assert_eq!(
        evaluate_ceiling(false, false, true, true, true),
        (Tier::ReadOnly, Some(Reason::SwitchOff))
    );
    assert_eq!(
        evaluate_ceiling(true, true, true, true, true),
        (Tier::ReadOnly, Some(Reason::ReadOnlyHost))
    );
    assert_eq!(
        evaluate_ceiling(true, false, false, true, true),
        (Tier::ReadOnly, Some(Reason::NoConversation))
    );
    assert_eq!(
        evaluate_ceiling(true, false, true, false, true),
        (Tier::ReadOnly, Some(Reason::ProjectNotAllowed))
    );
    assert_eq!(
        evaluate_ceiling(true, false, true, true, false),
        (Tier::ReadOnly, Some(Reason::NotGit))
    );
    assert_eq!(
        evaluate_ceiling(true, false, true, true, true),
        (Tier::InPlace, None)
    );
}

#[test]
fn gate_allows_in_place_up_to_20_lines_and_escalates_at_21() {
    let ctx = ctx_in_place();
    let ledger = ImpactLedger::default();

    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/main.rs", 10)),
        Verdict::Allow(Tier::InPlace)
    );
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/main.rs", 20)),
        Verdict::Allow(Tier::InPlace)
    );
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/main.rs", 21)),
        Verdict::Escalate(Tier::Delegate, Reason::Budget)
    );
}

#[test]
fn gate_escalates_on_second_file_and_recalculates_same_file_without_double_count() {
    let ctx = ctx_in_place();
    let mut ledger = ImpactLedger::default();
    ledger.record("src/lib.rs", 12);

    // Same file recalculated to 18 lines (<= 20) -> Allow(InPlace), not 12 + 18 = 30.
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/lib.rs", 18)),
        Verdict::Allow(Tier::InPlace)
    );

    // Case-insensitive match on Windows (and slash normalization).
    #[cfg(windows)]
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("SRC\\LIB.RS", 15)),
        Verdict::Allow(Tier::InPlace)
    );

    // Same file recalculated to 21 lines -> Escalate(Budget).
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/lib.rs", 21)),
        Verdict::Escalate(Tier::Delegate, Reason::Budget)
    );

    // Second distinct file -> Escalate(Budget).
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/other.rs", 1)),
        Verdict::Escalate(Tier::Delegate, Reason::Budget)
    );
}

#[test]
fn gate_respects_ceiling_and_never_downgrades_tier() {
    let ro = GateContext::new("C:/work/demo", Tier::ReadOnly)
        .with_ceiling_reason(Reason::ReadOnlyHost);
    assert_eq!(
        check(&ro, &ImpactLedger::default(), &Proposal::edit("src/lib.rs", 1)),
        Verdict::Refuse(Reason::ReadOnlyHost)
    );

    let ro_default = GateContext::new("C:/work/demo", Tier::ReadOnly);
    assert_eq!(
        check(&ro_default, &ImpactLedger::default(), &Proposal::edit("src/lib.rs", 1)),
        Verdict::Refuse(Reason::SwitchOff)
    );

    // Tier ordering prevents downgrade.
    assert!(Tier::ReadOnly < Tier::InPlace);
    assert!(Tier::InPlace < Tier::Delegate);
    assert_eq!(no_downgrade(Tier::InPlace, Tier::Delegate), Tier::Delegate);
    assert_eq!(no_downgrade(Tier::Delegate, Tier::InPlace), Tier::Delegate);

    // Ceiling == Delegate never allows InPlace.
    let del_ctx = GateContext::new("C:/work/demo", Tier::Delegate);
    assert_eq!(
        check(&del_ctx, &ImpactLedger::default(), &Proposal::edit("src/lib.rs", 2)),
        Verdict::Escalate(Tier::Delegate, Reason::Category)
    );

    // Proposal min_tier == Delegate never allows InPlace.
    let ctx = ctx_in_place();
    assert_eq!(
        check(
            &ctx,
            &ImpactLedger::default(),
            &Proposal::edit("src/lib.rs", 2).with_min_tier(Tier::Delegate)
        ),
        Verdict::Escalate(Tier::Delegate, Reason::Category)
    );
}

#[test]
fn gate_escalates_on_user_asked_verification_failed_and_live_agent() {
    let ctx = ctx_in_place();
    assert_eq!(
        check(
            &ctx,
            &ImpactLedger::default(),
            &Proposal::edit("src/lib.rs", 2).with_user_asked(true)
        ),
        Verdict::Escalate(Tier::Delegate, Reason::UserAsked)
    );

    let mut ledger = ImpactLedger::default();
    ledger.failed_checks = 2;
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/lib.rs", 2)),
        Verdict::Allow(Tier::InPlace)
    );
    ledger.failed_checks = 3;
    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/lib.rs", 2)),
        Verdict::Escalate(Tier::Delegate, Reason::VerificationFailed)
    );

    let live_ctx = ctx_in_place().with_live_agents(vec!["term-1".into()]);
    assert_eq!(
        check(&live_ctx, &ImpactLedger::default(), &Proposal::edit("src/lib.rs", 2)),
        Verdict::Escalate(Tier::Delegate, Reason::LiveAgent)
    );
}

#[test]
fn gate_refuses_dirty_tree_and_binary() {
    let mut dirty = BTreeSet::new();
    dirty.insert(PathBuf::from("src/lib.rs"));
    let ctx = ctx_in_place().with_user_dirty(dirty);

    assert_eq!(
        check(&ctx, &ImpactLedger::default(), &Proposal::edit("src/lib.rs", 2)),
        Verdict::Refuse(Reason::DirtyTree)
    );
    assert_eq!(
        check(&ctx, &ImpactLedger::default(), &Proposal::edit("src/other.rs", 2)),
        Verdict::Allow(Tier::InPlace)
    );

    assert_eq!(
        check(
            &ctx_in_place(),
            &ImpactLedger::default(),
            &Proposal::edit("src/lib.rs", 2).with_binary(true)
        ),
        Verdict::Refuse(Reason::Binary)
    );
    assert!(paths::is_binary_bytes(b"abc\x00def"));
    assert!(paths::is_binary_bytes(&[0xff, 0xfe, 0xfd]));
    assert!(!paths::is_binary_bytes(b"\xef\xbb\xbfhello\r\n"));
}

#[test]
fn path_guards_refuse_all_3_1_cases() {
    let ctx = ctx_in_place();
    let ledger = ImpactLedger::default();

    let path_refusals = [
        "../outside.rs",
        "src/../../outside.rs",
        "D:/other/file.rs",
        "//server/share/file.rs",
        "\\\\server\\share\\file.rs",
        "CON",
        "src/con.txt",
        "PRN",
        "AUX",
        "NUL",
        "COM1",
        "com9.rs",
        "LPT1",
        "lpt9.log",
        "src/file.rs:stream",
        "PROGRA~1/file.rs",
        "src/FILENA~2.RS",
        ".git.",
        "src/file.rs ",
        "src/file.rs.",
    ];
    for p in path_refusals {
        assert_eq!(
            check(&ctx, &ledger, &Proposal::edit(p, 1)),
            Verdict::Refuse(Reason::Path),
            "expected Reason::Path for {p}"
        );
    }

    let secret_refusals = [
        ".git/config",
        ".GIT/HEAD",
        ".ssh/id_ed25519",
        ".aws/credentials",
        ".gnupg/secring.gpg",
        ".kube/config",
        ".docker/config.json",
        ".azure/accessTokens.json",
        ".gcloud/creds.db",
        ".gemini/settings.json",
        ".claude/settings.json",
        ".config/gh/hosts.yml",
        ".terraform/terraform.tfstate",
        ".password-store/work.gpg",
        "appdata/local/token.json",
        ".codex/auth.json",
        ".gentle-shell/config.json",
        ".env",
        ".env.local",
        "config/secret.json",
        "config/credentials.ts",
        "config/secret_store.json",
        "credential_parser.ts/payload.txt",
        "certs/server.pem",
        "certs/private.key",
    ];
    for p in secret_refusals {
        assert_eq!(
            check(&ctx, &ledger, &Proposal::edit(p, 1)),
            Verdict::Refuse(Reason::Secret),
            "expected Reason::Secret for {p}"
        );
    }
}

#[test]
fn disk_validation_catches_nonexistent_and_escaping_symlinks() {
    let root = temp_dir("disk");
    let proj = root.join("proj");
    let outside = root.join("outside");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(proj.join("src/ok.rs"), "fn main() {}\n").unwrap();
    std::fs::write(proj.join("src/history.rs"), "// history\n").unwrap();
    std::fs::create_dir(proj.join("credential_parser.ts")).unwrap();
    std::fs::write(proj.join("credential_parser.ts/payload.txt"), "private").unwrap();
    std::fs::write(outside.join("leak.rs"), "secret\n").unwrap();

    assert!(paths::validate_existing_file_on_disk(&proj, Path::new("src/history.rs")).is_ok());
    assert_eq!(paths::validate_existing_file_on_disk(&proj, Path::new("credential_parser.ts/payload.txt")), Err(Reason::Secret));
    assert!(paths::validate_existing_file_on_disk(&proj, Path::new("src/ok.rs")).is_ok());
    assert_eq!(
        paths::validate_existing_file_on_disk(&proj, Path::new("src/missing.rs")),
        Err(Reason::Path)
    );

    // Symlink escaping project (may require Developer Mode on Windows; skip if OS denies).
    #[cfg(windows)]
    let link_res = std::os::windows::fs::symlink_file(
        outside.join("leak.rs"),
        proj.join("src/escape.rs"),
    );
    #[cfg(unix)]
    let link_res = std::os::unix::fs::symlink(
        outside.join("leak.rs"),
        proj.join("src/escape.rs"),
    );

    if link_res.is_ok() {
        assert_eq!(
            paths::validate_existing_file_on_disk(&proj, Path::new("src/escape.rs")),
            Err(Reason::Path)
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gate_escalates_all_3_2_categories_and_kinds() {
    let ctx = ctx_in_place();
    let ledger = ImpactLedger::default();

    for kind in [ProposalKind::Create, ProposalKind::Delete, ProposalKind::Rename] {
        assert_eq!(
            check(&ctx, &ledger, &Proposal::edit("src/new.rs", 1).with_kind(kind)),
            Verdict::Escalate(Tier::Delegate, Reason::Category),
            "expected Category escalation for kind {kind:?}"
        );
    }

    let category_paths = [
        "Cargo.toml",
        "src-tauri/Cargo.lock",
        "package.json",
        "pnpm-lock.yaml",
        "package-lock.json",
        "yarn.lock",
        "pyproject.toml",
        "requirements.txt",
        "requirements-dev.txt",
        "go.mod",
        "go.sum",
        "App.csproj",
        "App.sln",
        ".github/workflows/ci.yml",
        "Dockerfile",
        "Dockerfile.prod",
        "docker-compose.yml",
        "infra/main.tf",
        "config/app.yaml",
        "migrations/001_init.sql",
        "migration/up.sql",
        "db/query.sql",
        "prisma/schema.prisma",
        "db/schema.rb",
        "src-tauri/build.rs",
        "vite.config.ts",
        "eslint.config.mjs",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        "src-tauri/tauri.conf.json",
        "src-tauri/capabilities/default.json",
        "CLAUDE.md",
        "AGENTS.md",
        "GEMINI.md",
        ".cursorrules",
        ".cursor/rules.md",
        ".gitattributes",
        ".gitmodules",
        "vendor/lib.rs",
        "node_modules/pkg/index.js",
        "target/debug/out.rs",
        "dist/bundle.js",
        "build/gen.rs",
    ];
    for p in category_paths {
        assert_eq!(
            check(&ctx, &ledger, &Proposal::edit(p, 1)),
            Verdict::Escalate(Tier::Delegate, Reason::Category),
            "expected Category escalation for {p}"
        );
    }

    assert_eq!(
        check(&ctx, &ledger, &Proposal::edit("src/gen.rs", 1).with_generated(true)),
        Verdict::Escalate(Tier::Delegate, Reason::Category)
    );
    assert!(paths::has_generated_header("// @generated by tool\nfn a() {}"));
    assert!(paths::has_generated_header("/*\n * DO NOT EDIT\n */"));
    assert!(!paths::has_generated_header("1\n2\n3\n4\n5\n// DO NOT EDIT on line 6"));
}

fn make_session(id: &str, program: &str, cwd: &str, alive: bool, agents: Vec<AgentRun>) -> SessionInfo {
    SessionInfo {
        id: id.into(),
        program: program.into(),
        title: id.into(),
        cwd: cwd.into(),
        linked_session_id: None,
        started_ms: 1,
        alive,
        exit_code: if alive { None } else { Some(0) },
        idle_ms: None,
        agents,
    }
}

fn make_run(agent: &str, cwd: &str, ended_ms: Option<u64>) -> AgentRun {
    AgentRun {
        run_id: Some("run-1".into()),
        agent: agent.into(),
        cwd: cwd.into(),
        started_ms: 10,
        ended_ms,
        session_id: None,
    }
}

#[test]
fn live_agents_in_project_matches_l2_1a_semantics() {
    let root = temp_dir("live_agents");
    let proj = root.join("proj");
    let sub = proj.join("sub");
    let other = root.join("other");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&other).unwrap();

    let proj_str = proj.to_string_lossy().into_owned();
    let sub_str = sub.to_string_lossy().into_owned();
    let other_str = other.to_string_lossy().into_owned();

    let terminals = vec![
        // Idle shell: not live.
        make_session("idle-shell", PROGRAM_SHELL, &proj_str, true, vec![]),
        // Shell with finished run: not live.
        make_session(
            "finished-shell",
            PROGRAM_SHELL,
            &proj_str,
            true,
            vec![make_run("codex", &proj_str, Some(99))],
        ),
        // Shell with running agent in project subdir: LIVE.
        make_session(
            "active-shell-in-proj",
            PROGRAM_SHELL,
            &other_str,
            true,
            vec![make_run("claude", &sub_str, None)],
        ),
        // Shell with running agent in other project: not live.
        make_session(
            "active-shell-other",
            PROGRAM_SHELL,
            &other_str,
            true,
            vec![make_run("claude", &other_str, None)],
        ),
        // Native agent unlinked in project: LIVE.
        make_session("native-unlinked", "codex", &proj_str, true, vec![make_run("codex", &proj_str, None)]),
        // Native agent linked (empty agents vec) in project: LIVE.
        make_session("native-linked-empty", "claude", &proj_str, true, vec![]),
        // Test shell in project: not live.
        make_session("test-shell", PROGRAM_TEST_SHELL, &proj_str, true, vec![]),
        // Dead native agent in project: not live.
        make_session("dead-native", "codex", &proj_str, false, vec![]),
        // Native agent outside project: not live.
        make_session("native-other", "codex", &other_str, true, vec![]),
    ];

    let live = live_agents_in_project(&proj, &terminals);
    assert_eq!(
        live,
        vec![
            "active-shell-in-proj".to_string(),
            "native-unlinked".to_string(),
            "native-linked-empty".to_string(),
        ]
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn path_guards_refuse_device_names_with_spaces_before_dot_and_curdir_only_paths() {
    let ctx = ctx_in_place();
    let ledger = ImpactLedger::default();

    for p in [
        "src/CON .txt",
        "NUL .rs",
        "COM1  .log",
        "src/PRN .md",
        "AUX .json",
        "LPT9 .txt",
        ".",
        "./",
        "./.",
        "C:/work/demo/.",
    ] {
        assert_eq!(
            check(&ctx, &ledger, &Proposal::edit(p, 1)),
            Verdict::Refuse(Reason::Path),
            "expected Reason::Path for {p}"
        );
    }
}

#[test]
fn a_nul_byte_past_8192_bytes_is_still_detected_as_binary() {
    let mut big = vec![b'a'; 9000];
    big[8500] = 0;
    assert!(paths::is_binary_bytes(&big));
}

/// The Unix sibling of the Windows advisories test: an absolute proposal, `user_dirty` or ledger path inside the project
/// normalizes against it, and (unlike on Windows) letter case counts.
#[cfg(unix)]
#[test]
fn advisories_absolute_paths_normalize_against_the_project_and_keep_their_case_on_unix() {
    let ctx = GateContext::new("/work/demo", Tier::InPlace);
    let ledger = ImpactLedger::default();
    assert_eq!(check(&ctx, &ledger, &Proposal::edit("/work/demo/src/lib.rs", 5)), Verdict::Allow(Tier::InPlace));
    assert_eq!(
        paths::relative_to_project(Path::new("/work/demo"), Path::new("/work/demo/src/lib.rs")),
        Path::new("src/lib.rs")
    );
    assert_eq!(
        paths::relative_to_project(Path::new("/work/demo"), Path::new("/WORK/demo/src/lib.rs")),
        Path::new("/WORK/demo/src/lib.rs"),
        "another case is another folder on Unix"
    );
    assert_eq!(check(&ctx, &ledger, &Proposal::edit("/WORK/demo/src/lib.rs", 5)), Verdict::Refuse(Reason::Path));

    let mut dirty = BTreeSet::new();
    dirty.insert(PathBuf::from("/work/demo/src/dirty.rs"));
    let ctx_dirty = GateContext::new("/work/demo", Tier::InPlace).with_user_dirty(dirty);
    assert_eq!(check(&ctx_dirty, &ledger, &Proposal::edit("src/dirty.rs", 1)), Verdict::Refuse(Reason::DirtyTree));

    let mut abs_ledger = ImpactLedger::default();
    abs_ledger.record("/work/demo/src/lib.rs", 12);
    assert_eq!(check(&ctx, &abs_ledger, &Proposal::edit("src/lib.rs", 15)), Verdict::Allow(Tier::InPlace));
    assert_eq!(
        check(&ctx, &abs_ledger, &Proposal::edit("src/other.rs", 1)),
        Verdict::Escalate(Tier::Delegate, Reason::Budget)
    );
}

#[cfg(windows)]
#[test]
fn advisories_verbatim_prefix_full_binary_scan_and_path_normalization() {
    // 1. Verbatim \\?\ project prefix matches non-verbatim absolute proposal path.
    let ctx_verbatim = GateContext::new(r"\\?\C:\work\demo", Tier::InPlace);
    let ledger = ImpactLedger::default();
    assert_eq!(
        check(
            &ctx_verbatim,
            &ledger,
            &Proposal::edit(r"C:\work\demo\src\lib.rs", 5)
        ),
        Verdict::Allow(Tier::InPlace)
    );
    assert_eq!(
        paths::relative_to_project(
            Path::new(r"\\?\C:\work\demo"),
            Path::new(r"C:\work\demo\src\lib.rs")
        ),
        Path::new(r"src\lib.rs")
    );

    // 2. NUL byte past 8192 bytes is still detected as binary.
    let mut big = vec![b'a'; 9000];
    big[8500] = 0;
    assert!(paths::is_binary_bytes(&big));

    // 3. Absolute user_dirty and absolute ledger.files normalize against ctx.project.
    let mut dirty = BTreeSet::new();
    dirty.insert(PathBuf::from(r"C:\work\demo\src\dirty.rs"));
    let ctx_dirty = GateContext::new(r"\\?\C:\work\demo", Tier::InPlace).with_user_dirty(dirty);
    assert_eq!(
        check(&ctx_dirty, &ledger, &Proposal::edit("src/dirty.rs", 1)),
        Verdict::Refuse(Reason::DirtyTree)
    );

    let mut abs_ledger = ImpactLedger::default();
    abs_ledger.record(r"C:\work\demo\src\lib.rs", 12);
    assert_eq!(
        check(&ctx_verbatim, &abs_ledger, &Proposal::edit("src/lib.rs", 15)),
        Verdict::Allow(Tier::InPlace)
    );
    assert_eq!(
        check(&ctx_verbatim, &abs_ledger, &Proposal::edit("src/other.rs", 1)),
        Verdict::Escalate(Tier::Delegate, Reason::Budget)
    );
}

#[cfg(windows)]
#[test]
fn advisory_in_project_symlink_to_escalated_file_cannot_bypass_3_2() {
    use std::os::windows::fs::symlink_file;

    let root = temp_dir("symlink_3_2");
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let link = src.join("alias.txt");
    if symlink_file(root.join("Cargo.toml"), &link).is_err() {
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let (_, canon_rel) = paths::validate_existing_file_with_rel(&root, Path::new("src/alias.txt"))
        .expect("in-project symlink should resolve");
    let ctx = GateContext::new(&root, Tier::InPlace);
    assert_eq!(
        check(&ctx, &ImpactLedger::default(), &Proposal::edit(canon_rel, 1)),
        Verdict::Escalate(Tier::Delegate, Reason::Category)
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
mod unix_system_dirs {
    use super::*;
    use crate::platform_paths::UNIX_SYSTEM_DIRS;

    #[test]
    fn a_project_inside_a_system_directory_never_authorizes_a_write() {
        for name in UNIX_SYSTEM_DIRS {
            for project in [format!("/{name}"), format!("/{name}/proj"), format!("/{name}/a/b")] {
                assert_eq!(
                    paths::classify_write_path(Path::new(&project), Path::new("src/lib.rs")),
                    paths::PathGuard::Refuse(Reason::Path),
                    "{project}"
                );
            }
        }
    }

    #[test]
    fn a_project_whose_name_only_starts_like_a_system_directory_or_differs_in_case_is_allowed() {
        for project in ["/etcetera", "/Etc/proj", "/ETC", "/usr2/p", "/tmp/etc", "/tmp/usr/bin", "/home/aether/project"] {
            assert_eq!(paths::classify_write_path(Path::new(project), Path::new("src/lib.rs")), paths::PathGuard::Ok, "{project}");
        }
    }

    #[test]
    fn the_filesystem_root_is_never_a_project() {
        assert_eq!(paths::classify_write_path(Path::new("/"), Path::new("src/lib.rs")), paths::PathGuard::Refuse(Reason::Path));
    }

    #[test]
    fn on_disk_a_project_below_a_system_directory_and_a_link_into_etc_are_refused_while_tmp_works() {
        let root = temp_dir("sysdirs");
        let proj = root.join("proj");
        std::fs::create_dir_all(proj.join("src")).unwrap();
        std::fs::write(proj.join("src/ok.rs"), "fn main() {}\n").unwrap();
        std::os::unix::fs::symlink("/etc", proj.join("etc-link")).unwrap();
        std::os::unix::fs::symlink("/etc/os-release", proj.join("src/os-release.txt")).unwrap();
        assert!(paths::validate_existing_file_on_disk(&proj, Path::new("src/ok.rs")).is_ok(), "/tmp is allowed");
        for rel in ["etc-link/os-release", "src/os-release.txt"] {
            assert_eq!(paths::validate_existing_file_on_disk(&proj, Path::new(rel)), Err(Reason::Path), "{rel}");
        }
        // A link to a project that sits in /etc: the real path decides, as a junction does on Windows.
        let hidden = root.join("alias");
        std::os::unix::fs::symlink("/etc", &hidden).unwrap();
        assert_eq!(paths::validate_existing_file_on_disk(&hidden, Path::new("hosts")), Err(Reason::Path));
        assert_eq!(paths::validate_existing_file_on_disk(Path::new("/etc"), Path::new("hosts")), Err(Reason::Path));
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(unix)]
mod aether_data_dirs {
    use super::*;
    use crate::platform_paths::fixture::Fixture;
    use crate::platform_paths::with_env_for_test;

    #[test]
    fn a_project_that_is_aether_s_folder_or_inside_it_never_authorizes_a_write() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    for project in [folder.clone(), folder.join("child"), folder.join("a/b")] {
                        assert_eq!(paths::classify_write_path(&project, Path::new("src/lib.rs")), paths::PathGuard::Refuse(Reason::Path), "{mode:?} {project:?}");
                    }
                }
            });
        }
    }

    #[test]
    fn a_target_that_lands_in_aether_s_folder_from_a_project_above_it_is_refused() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    let (parent, name) = (folder.parent().unwrap(), folder.file_name().unwrap());
                    for target in [Path::new(name).join("aether.db"), Path::new(name).join("a/b.txt")] {
                        assert_eq!(paths::classify_write_path(parent, &target), paths::PathGuard::Refuse(Reason::Secret), "{mode:?} {parent:?} {target:?}");
                        // The same target spelled absolutely.
                        assert_eq!(paths::classify_write_path(parent, &parent.join(&target)), paths::PathGuard::Refuse(Reason::Secret), "{mode:?} {parent:?} {target:?} absolute");
                    }
                }
            });
        }
    }

    #[test]
    fn on_disk_the_database_cannot_be_validated_as_an_edit_target_from_the_folder_or_from_above() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.protected(mode) {
                    let file = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().file_name();
                    assert_eq!(paths::validate_existing_file_on_disk(&folder, Path::new(&file)), Err(Reason::Path), "{mode:?} {folder:?}");
                    let (parent, name) = (folder.parent().unwrap(), folder.file_name().unwrap());
                    assert_eq!(paths::validate_existing_file_on_disk(parent, &Path::new(name).join(&file)), Err(Reason::Secret), "{mode:?} from {parent:?}");
                }
            });
        }
    }

    #[test]
    fn a_sibling_such_as_aether_notes_and_an_ordinary_project_keep_accepting_edits() {
        let fx = Fixture::new();
        for mode in Fixture::modes() {
            with_env_for_test(fx.env(mode), || {
                for folder in fx.allowed(mode) {
                    assert_eq!(paths::classify_write_path(&folder, Path::new("src/lib.rs")), paths::PathGuard::Ok, "{mode:?} {folder:?}");
                    let file = std::fs::read_dir(&folder).unwrap().filter_map(Result::ok).find(|e| e.path().is_file()).unwrap().file_name();
                    assert!(paths::validate_existing_file_on_disk(&folder, Path::new(&file)).is_ok(), "{mode:?} {folder:?}");
                }
                let parent = fx.home.join(".local/share");
                assert_eq!(paths::classify_write_path(&parent, Path::new("other/notes.txt")), paths::PathGuard::Ok, "{mode:?} a project above a sibling");
            });
        }
    }
}

#[test]
fn what_runs_by_itself_is_told_apart_from_what_only_has_to_be_named() {
    use paths::{guarded, noted, Guarded};
    for (path, kind) in [(".github/workflows/ci.yml", Guarded::Ci), (".gitlab-ci.yml", Guarded::Ci), (".aether/project.json", Guarded::Aether), ("src-tauri/capabilities/main.json", Guarded::Capabilities),
        ("docs/CLAUDE.md", Guarded::AgentRules), (".cursor/rules/a.mdc", Guarded::AgentRules), (".husky/pre-commit", Guarded::Hooks), (".gitattributes", Guarded::GitFiles), ("lib/.gitmodules", Guarded::GitFiles)] {
        assert_eq!(guarded(Path::new(path)), Some(kind), "{path}");
    }
    for path in ["Cargo.toml", "package-lock.json", "compose.yaml", "Dockerfile", "build.rs", "db/migrations/1.sql", "config/app.yml"] {
        assert!(guarded(Path::new(path)).is_none() && noted(Path::new(path)).is_some(), "{path}");
    }
    for path in ["src/main.rs", "docs/agents.txt", "README.md", "src/capabilities.rs"] { assert!(guarded(Path::new(path)).is_none() && noted(Path::new(path)).is_none(), "{path}"); }
}

/// The interactive chat: no number of lines or files, and only the words open what stays closed.
#[test]
fn the_direct_gate_follows_the_words_and_not_the_size() {
    let ctx = GateContext::new("/w/app", Tier::InPlace).with_direct(true).with_user_dirty([PathBuf::from("mine.rs")].into());
    let mut ledger = ImpactLedger::default();
    ledger.record("other.rs", 500);
    for kind in [ProposalKind::Edit, ProposalKind::Create, ProposalKind::Delete, ProposalKind::Rename] {
        assert_eq!(check(&ctx, &ledger, &Proposal::edit("Cargo.toml", 900).with_kind(kind)), Verdict::Allow(Tier::InPlace));
    }
    let ci = || Proposal::edit(".github/workflows/ci.yml", 1);
    assert_eq!(check(&ctx, &ledger, &ci()), Verdict::Refuse(Reason::Guarded));
    assert_eq!(check(&ctx, &ledger, &ci().with_words(true, false)), Verdict::Allow(Tier::InPlace));
    assert_eq!(check(&ctx, &ledger, &Proposal::edit("mine.rs", 1).with_words(true, false)), Verdict::Refuse(Reason::DirtyTree));
    assert_eq!(check(&ctx, &ledger, &Proposal::edit("mine.rs", 1).with_words(true, true)), Verdict::Allow(Tier::InPlace));
    assert_eq!(check(&ctx.clone().with_live_agents(vec!["t".into()]), &ledger, &Proposal::edit("a.rs", 1)), Verdict::Refuse(Reason::LiveAgent));
    // The supervised host never reads the words.
    assert_eq!(check(&ctx.with_direct(false), &ImpactLedger::default(), &ci().with_words(true, true)), Verdict::Escalate(Tier::Delegate, Reason::Category));
}
