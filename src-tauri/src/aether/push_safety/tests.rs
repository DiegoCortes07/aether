use super::*;
use crate::aether::workspace::SystemRunner;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Repo(PathBuf);
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn new_repo() -> Repo {
    let dir = std::env::temp_dir().join(format!(
        "aether-push-safety-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    run_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    Repo(dir)
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit_files(dir: &Path, files: &[(&str, &[u8])], message: &str) -> String {
    for (rel, data) in files {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, data).unwrap();
    }
    if !files.is_empty() {
        run_git(dir, &["add", "-A"]);
    }
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Safety Fixture",
            "-c",
            "user.email=safety@example.invalid",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            message,
        ])
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "commit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    run_git(dir, &["rev-parse", "HEAD"])
}

fn real_sk_secret() -> String {
    format!("sk-proj-{}", "K9xR4mQ2vL8pN7wT3yB6zF1hJ5cD0aE")
}

fn real_ghp_secret() -> String {
    format!("ghp{}{}", '_', "8aK3mP9xQ2vL7nR4tW6yB1cD5eF0gH2j")
}

fn real_akia_secret() -> String {
    format!("AKIA{}", "47CRW9X2K8LMNPQR")
}

fn real_jwt_secret() -> String {
    format!(
        "{}.{}.{}",
        "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
        "eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkFsaWNlIn0",
        "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"
    )
}

fn real_pem_block() -> String {
    format!(
        "-----BEGIN RSA {} KEY-----\nMIIEpAIBAAKCAQEA2mZ3k8vX9pL4qW7rT1yU6iO0aS5dF8gH2jK4lZ9xC3vB6nM1\n-----END RSA {} KEY-----\n",
        "PRIVATE", "PRIVATE"
    )
}

#[test]
fn test_fixtures_deletions_header_only_jwt_escaped_pem_and_large_name_only_pass() {
    let repo = new_repo();
    // Base commit contains a real secret and test strings so a later commit can delete them cleanly.
    let base_secret = real_ghp_secret();
    let old_fixture = format!("ghp{}{}", '_', "abcdefghijklmnopqrstuvwxyz0123456789");
    let base = commit_files(
        &repo.0,
        &[
            ("README.md", b"# repo\n"),
            ("src/old_leak.txt", format!("legacy={base_secret}\n").as_bytes()),
            ("src/aether/compute/auto/tests.rs", format!("const S: &str = \"{old_fixture}\";\n").as_bytes()),
            ("src/aether/purpose/evidence.rs", b"fn prod() -> &'static str { \"ok\" }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn existing() {}\n}\n"),
        ],
        "base",
    );

    // 1. Deletion-only commit (like `befb5dcd`) removing both a real secret and a test fixture.
    commit_files(
        &repo.0,
        &[
            ("src/old_leak.txt", b"legacy=removed\n"),
            ("src/aether/compute/auto/tests.rs", b"const S: &str = \"cleaned\";\n"),
        ],
        "remove legacy token",
    );

    // 2. All 10 live false-positive fixture patterns across test files and inline #[cfg(test)] modules.
    let record_rs = format!(
        "pub fn clean() {{}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn redaction() {{\n        let cases = [\n            \"-----BEGIN {} KEY-----\\nabc\",\n            \"Use Bearer eyJhbGciOiJIUzI1NiJ9\",\n            \"Key sk-proj-abc1234567890\",\n            \"Slack xoxb-1234-5678\",\n        ];\n        assert_eq!(cases.len(), 4);\n    }}\n}}\n",
        "PRIVATE"
    );
    let evidence_edit = "fn prod() -> &'static str { \"ok\" }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn existing() {\n        let raw_project = \"C:/work/sk-1234567890abcdefghijklmnop/repo\";\n        assert!(!raw_project.is_empty());\n    }\n}\n";
    let triage_rs = "pub fn ok() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn triage_redacts() {\n        let payload = r#\"{\"goal_id\":10,\"reason\":\"sk-1234567890abcdefghijklmnop\"}\"#;\n        assert!(!payload.is_empty());\n    }\n}\n";
    let visual_rs = "pub fn render() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn masks_row() {\n        let row = \"token=sk-live-secret-999999\";\n        assert!(!row.is_empty());\n    }\n}\n";
    let purpose_tests = "fn goal_test() {\n    let s = \"Use sk-proj-abc1234567890\";\n    let _ = (s, \"sk-dummy-000000000000\", \"ghp_fake_example_token\");\n}\n";
    let deliver_tests = "fn deliver_test() {\n    let s = \"API Error: 401 sk-proj-abcdefghijklmnopqrstuvwxyz0123456789\";\n    assert!(!s.is_empty());\n}\n";
    let vm_tests = format!(
        "fn vm_key_header() {{\n    assert!(\"x\".starts_with(\"-----BEGIN OPENSSH {} KEY-----\"));\n}}\n",
        "PRIVATE"
    );
    let js_test = "test('redacts', () => { const k = 'sk-example-1234567890'; expect(k).toBeTruthy(); });\n";
    let prod_header_jwt = "pub const HEADER_ONLY_JWT_DOC: &str = \"Use Bearer eyJhbGciOiJIUzI1NiJ9\";\n";

    commit_files(
        &repo.0,
        &[
            ("src/aether/purpose/record.rs", record_rs.as_bytes()),
            ("src/aether/purpose/evidence.rs", evidence_edit.as_bytes()),
            ("src/aether/purpose/triage.rs", triage_rs.as_bytes()),
            ("src/tui/visual_capture.rs", visual_rs.as_bytes()),
            ("src/aether/tests/purpose_tests.rs", purpose_tests.as_bytes()),
            ("src/aether/compute/auto/deliver/tests.rs", deliver_tests.as_bytes()),
            ("src/aether/compute/vm/tests.rs", vm_tests.as_bytes()),
            ("web/auth.test.ts", js_test.as_bytes()),
            ("src/docs_example.rs", prod_header_jwt.as_bytes()),
        ],
        "add test fixtures",
    );

    // 3. Exceed 64 KiB `--name-only` stdout (like 129 commits emitting ~69.6 KiB) with long file paths.
    let mut many_paths: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..900 {
        many_paths.push((
            format!("packages/module_long_directory_name_segment_{:03}/subpath_component_alpha/file_{:04}.txt", i / 20, i),
            b"clean\n".to_vec(),
        ));
    }
    let refs: Vec<(&str, &[u8])> = many_paths.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let tip = commit_files(&repo.0, &refs, "many clean files exceeding 64 KiB name-only");

    let count = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip], &[base])
        .expect("synthetic test fixtures, deletions, and >64 KiB name-only must pass");
    assert_eq!(count, 3);
}

#[test]
fn real_secrets_and_sensitive_paths_are_strictly_blocked_everywhere_without_leaking_values() {
    let cases: Vec<(&str, &str, String, &str)> = vec![
        ("prod-sk", "src/client.rs", format!("const KEY: &str = \"{}\";\n", real_sk_secret()), "api-key-sk"),
        ("test-real-sk", "src/client/tests.rs", format!("const KEY: &str = \"{}\";\n", real_sk_secret()), "api-key-sk"),
        ("test-real-ghp", "src/tests/auth_tests.rs", format!("const T: &str = \"{}\";\n", real_ghp_secret()), "github-token"),
        ("test-real-akia", "src/aws_tests.rs", format!("const A: &str = \"{}\";\n", real_akia_secret()), "aws-access-key"),
        ("prod-synthetic-sk", "src/prod.rs", "const K: &str = \"sk-1234567890abcdefghijklmnop\";\n".into(), "api-key-sk"),
        (
            "after-external-cfg-test",
            "src/mod_decl.rs",
            "#[cfg(test)]\nmod external_tests;\npub const LEAK: &str = \"sk-1234567890abcdefghijklmnop\";\n".into(),
            "api-key-sk",
        ),
        (
            "after-closed-cfg-test",
            "src/closed_cfg.rs",
            "#[cfg(test)]\nmod tests {\n    fn ok() {}\n}\npub const LEAK: &str = \"sk-1234567890abcdefghijklmnop\";\n".into(),
            "api-key-sk",
        ),
        ("real-3part-jwt", "src/tests/jwt_tests.rs", format!("const J: &str = \"{}\";\n", real_jwt_secret()), "jwt-token"),
        ("real-multiline-pem", "src/tests/key_tests.rs", real_pem_block(), "private-key-pem"),
        (
            "escaped-gcp-json-pem",
            "src/tests/gcp_tests.rs",
            format!(
                "{{\"private_key\":\"-----BEGIN {} KEY-----\\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC\\n\"}}\n",
                "PRIVATE"
            ),
            "private-key-pem",
        ),
        (
            "split-concat-pem",
            "src/tests/concat_tests.rs",
            format!(
                "const K: &str = concat!(\n    \"-----BEGIN RSA {} KEY-----\\n\",\n    \"MIIEpAIBAAKCAQEA2mZ3k8vX9pL4qW7rT1yU6iO0aS5dF8gH\"\n);\n",
                "PRIVATE"
            ),
            "private-key-pem",
        ),
        (
            "url-password",
            "src/db.rs",
            format!("const U: &str = \"postgres://admin:{}@db.example.com/app\";\n", "s3cretpw9"),
            "url-with-password",
        ),
    ];

    for (label, path, content, expected_rule) in cases {
        let repo = new_repo();
        let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
        let tip = commit_files(&repo.0, &[(path, content.as_bytes())], "add secret");
        let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base])
            .expect_err(&format!("{label} must be blocked"));
        match &err {
            OutgoingFailure::SecretMatch { commit, path: reported_path, rule } => {
                assert_eq!(commit, &tip[..8], "{label}");
                assert_eq!(reported_path, path, "{label}");
                assert_eq!(*rule, expected_rule, "{label}");
            }
            other => panic!("{label}: expected SecretMatch, got {other:?}"),
        }
        let msg = err.compute_message(true);
        assert!(msg.contains(&tip[..8]) && msg.contains(path) && msg.contains(expected_rule), "{label}: {msg}");
        for secret in [real_sk_secret(), real_ghp_secret(), real_akia_secret(), real_jwt_secret(), "s3cretpw9".into()] {
            assert!(!msg.contains(&secret), "{label}: error message leaked secret: {msg}");
            assert!(!err.publish_message().contains(&secret), "{label}: publish message leaked secret");
        }
    }

    // Sensitive filenames remain blocked everywhere, even inside `tests/`.
    for sensitive_path in [".env", "tests/.env.local", "tests/id_rsa", "keys/server.pem", "config/credentials.json"] {
        let repo = new_repo();
        let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
        let tip = commit_files(&repo.0, &[(sensitive_path, b"EMPTY=1\n")], "add sensitive file");
        let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base]).unwrap_err();
        assert_eq!(
            err,
            OutgoingFailure::SensitivePath { commit: tip[..8].to_owned(), path: sensitive_path.to_owned() },
            "{sensitive_path}"
        );
        let msg = err.compute_message(true);
        assert!(msg.contains(&tip[..8]) && msg.contains(sensitive_path), "{msg}");
    }

    // Secret in commit message is strictly blocked and never leaked.
    let repo = new_repo();
    let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
    let secret = real_ghp_secret();
    let tip = commit_files(&repo.0, &[("clean.txt", b"ok\n")], &format!("deploy with {secret}"));
    let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base]).unwrap_err();
    assert_eq!(err, OutgoingFailure::SecretInMessage { commit: tip[..8].to_owned(), rule: "github-token" });
    assert!(!err.compute_message(true).contains(&secret));
    assert!(!err.publish_message().contains(&secret));
}

#[test]
fn secret_added_then_deleted_within_outgoing_range_remains_blocked() {
    let repo = new_repo();
    let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
    let added = commit_files(&repo.0, &[("leak.rs", format!("const K: &str = \"{}\";\n", real_sk_secret()).as_bytes())], "add");
    let tip = commit_files(&repo.0, &[("leak.rs", b"const K: &str = \"\";\n")], "remove");
    let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip], &[base]).unwrap_err();
    assert_eq!(
        err,
        OutgoingFailure::SecretMatch { commit: added[..8].to_owned(), path: "leak.rs".into(), rule: "api-key-sk" }
    );
}

#[test]
fn binary_secret_in_mixed_commit_fails_closed() {
    let repo = new_repo();
    let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
    let mut bin = vec![0u8, 1, 2, 3, 0, 255];
    bin.extend_from_slice(real_ghp_secret().as_bytes());
    bin.extend_from_slice(&[0u8, 4, 5]);
    let tip = commit_files(
        &repo.0,
        &[
            ("src/tests.rs", b"const S: &str = \"sk-1234567890abcdefghijklmnop\";\n"),
            ("assets/payload.bin", &bin),
        ],
        "mixed test fixture and binary secret",
    );
    let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base]).unwrap_err();
    assert_eq!(
        err,
        OutgoingFailure::SecretMatch {
            commit: tip[..8].to_owned(),
            path: "assets/payload.bin".into(),
            rule: "binary-secret-match",
        }
    );
}

#[test]
fn structured_failures_cover_shallow_too_many_commits_and_output_limit() {
    struct Stub {
        shallow: &'static str,
        rev_list: String,
        name_only_err: Option<&'static str>,
    }
    impl Runner for Stub {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("inspect_outgoing must use run_readonly_git_long")
        }
        fn run_readonly_git(&self, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("inspect_outgoing must use run_readonly_git_long")
        }
        fn run_readonly_git_long(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
            if args.iter().any(|a| a == "--is-shallow-repository") {
                return Ok((0, format!("{}\n", self.shallow)));
            }
            if args.iter().any(|a| a == "rev-list") {
                return Ok((0, self.rev_list.clone()));
            }
            if args.iter().any(|a| a == "--name-only") {
                if let Some(err) = self.name_only_err {
                    return Err(err.to_owned());
                }
                return Ok((0, String::new()));
            }
            Ok((0, String::new()))
        }
    }

    let tip = "a".repeat(40);
    let shallow_stub = Stub { shallow: "true", rev_list: String::new(), name_only_err: None };
    let err = inspect_outgoing_detailed(&shallow_stub, Path::new("."), &[tip.clone()], &[]).unwrap_err();
    assert_eq!(err, OutgoingFailure::ShallowRepository);
    assert!(err.compute_message(true).contains("unshallow"));

    let commits_257 = (0..257).map(|i| format!("{i:040x}")).collect::<Vec<_>>().join("\n");
    let many_stub = Stub { shallow: "false", rev_list: commits_257, name_only_err: None };
    let err = inspect_outgoing_detailed(&many_stub, Path::new("."), &[tip.clone()], &[]).unwrap_err();
    assert_eq!(err, OutgoingFailure::TooManyCommits { limit: 256 });
    assert!(err.compute_message(true).contains("más de 256 commits"));

    let limit_stub = Stub {
        shallow: "false",
        rev_list: format!("{tip}\n"),
        name_only_err: Some("la salida excedió el límite o no se pudo leer"),
    };
    let err = inspect_outgoing_detailed(&limit_stub, Path::new("."), &[tip], &[]).unwrap_err();
    assert_eq!(err, OutgoingFailure::OutputLimitExceeded { step: "name-only", bytes: MAX_BYTES });
    assert!(err.compute_message(true).contains("name-only"));
}

#[test]
fn live_repo_history_range_a607c5c1_to_16ca1ce5_passes_cleanly() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some(repo_root) = manifest_dir.parent() else { return };
    let resolve = |rev: &str| -> Option<String> {
        let out = Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
            .current_dir(repo_root)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8(out.stdout).ok().map(|s| s.trim().to_owned()))
            .flatten()
            .filter(|s| oid(s))
    };
    let (Some(base), Some(tip)) = (resolve("a607c5c1"), resolve("16ca1ce5")) else {
        return;
    };
    let count = inspect_outgoing_detailed(&SystemRunner, repo_root, &[tip], &[base])
        .expect("live history a607c5c1..16ca1ce5 (129 commits, 69.6 KiB name-only, 10 test-fixture/deletion commits) must pass");
    assert_eq!(count, 129);
}

#[test]
fn diff_header_spoofing_in_hunk_cannot_bypass_secret_detection() {
    // 1. A literal `++ /dev/null` line inside a hunk (emitted as `+++ /dev/null`) must not clear current_path.
    let repo = new_repo();
    let base = commit_files(&repo.0, &[("src/app.rs", b"fn a() {}\n")], "init");
    let spoof_null = format!("fn a() {{}}\n// note\n++ /dev/null\nconst K: &str = \"{}\";\n", real_sk_secret());
    let tip = commit_files(&repo.0, &[("src/app.rs", spoof_null.as_bytes())], "spoof dev null");
    let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base]).unwrap_err();
    assert_eq!(
        err,
        OutgoingFailure::SecretMatch {
            commit: tip[..8].to_owned(),
            path: "src/app.rs".into(),
            rule: "api-key-sk",
        }
    );

    // 2. A literal `++ b/tests.rs` line inside a hunk must not spoof current_path into a test file.
    let repo2 = new_repo();
    let base2 = commit_files(&repo2.0, &[("src/prod.rs", b"fn p() {}\n")], "init");
    let spoof_test = "fn p() {}\n++ b/tests.rs\nconst K: &str = \"sk-1234567890abcdefghijklmnop\";\n";
    let tip2 = commit_files(&repo2.0, &[("src/prod.rs", spoof_test.as_bytes())], "spoof test path");
    let err2 = inspect_outgoing_detailed(&SystemRunner, &repo2.0, &[tip2.clone()], &[base2]).unwrap_err();
    assert_eq!(
        err2,
        OutgoingFailure::SecretMatch {
            commit: tip2[..8].to_owned(),
            path: "src/prod.rs".into(),
            rule: "api-key-sk",
        }
    );
}

#[test]
fn pem_literal_exemption_blocks_prod_files_same_line_concat_and_multiline_or_encrypted_arrays() {
    let pem_hdr = format!("-----BEGIN RSA {} KEY-----", "PRIVATE");
    let pem_end = format!("-----END RSA {} KEY-----", "PRIVATE");
    let b64 = "MIIEpAIBAAKCAQEA2mZ3k8vX9pL4qW7rT1yU6iO0aS5dF8gH2jK4lZ9xC3vB6nM1";

    let cases: [(&str, &str, String); 4] = [
        // (a) Non-test file even with single-line quoted header
        ("prod-pem-literal", "src/prod.rs", format!("const P: &str = \"{pem_hdr}\";\n")),
        // (b) Same-line concatenation after closing quote inside a test file
        ("same-line-concat", "src/tests.rs", format!("const P: &str = \"{pem_hdr}\\n\" + \"{b64}\";\n")),
        // (c) Encrypted multiline PEM array with Proc-Type before base64 body
        (
            "encrypted-pem-array",
            "src/tests.rs",
            format!("const LINES: &[&str] = &[\n    \"{pem_hdr}\",\n    \"Proc-Type: 4,ENCRYPTED\",\n    \"DEK-Info: AES-128-CBC,0123456789ABCDEF\",\n    \"\",\n    \"{b64}\",\n    \"{pem_end}\",\n];\n"),
        ),
        // (d) Multiline PEM array with comment/blank line before base64 body
        (
            "comment-separated-pem-array",
            "src/tests.rs",
            format!("const LINES: &[&str] = &[\n    \"{pem_hdr}\",\n    // key body follows\n    \"\",\n    \"{b64}\",\n];\n"),
        ),
    ];

    for (label, path, body) in cases {
        let repo = new_repo();
        let base = commit_files(&repo.0, &[("README.md", b"init\n")], "init");
        let tip = commit_files(&repo.0, &[(path, body.as_bytes())], label);
        let err = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base])
            .expect_err(&format!("case {label} must be blocked"));
        assert_eq!(
            err,
            OutgoingFailure::SecretMatch {
                commit: tip[..8].to_owned(),
                path: path.into(),
                rule: "private-key-pem",
            },
            "case {label}"
        );
    }
}
