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
            OutgoingFailure::SecretMatch { commit, path: reported_path, line, rule } => {
                assert_eq!(commit, &tip[..8], "{label}");
                assert_eq!(reported_path, path, "{label}");
                assert_eq!(*rule, expected_rule, "{label}");
                let number = line.expect("a text file has lines");
                assert!(msg_names_line(&err, number), "{label}: {}", err.compute_message(true));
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
        OutgoingFailure::SecretMatch { commit: added[..8].to_owned(), path: "leak.rs".into(), line: Some(1), rule: "api-key-sk" }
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
            line: None,
            rule: "binary-secret-match",
        }
    );
    assert!(!err.compute_message(true).contains("línea"));
}

/// A PDF may hold the picture of its first page in base64, where one line in a few thousand opens like an OpenPGP key.
/// Nobody reads the bytes of a binary, so there only what cannot come up by chance counts.
#[test]
fn a_picture_inside_a_binary_is_not_a_key() {
    let pdf = |line: &str| format!("%PDF-1.6\r\0<xmpGImg:image>/9j/4AAQSkZJRgABAgEBLAEsAAD&#xA;{line}&#xA;</xmpGImg:image>");
    let picture = key_body(&[0x95, 0x05, 0x86, 4, 0x65, 0x1f, 0x2e, 0x3d, 1, 0x0c, 0], 57);
    assert_eq!(stopped("docs/informe.pdf", &pdf(&picture)), None);
    assert_eq!(stopped("docs/informe.pdf", &pdf(&rsa_body())), Some((None, "binary-secret-match")));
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
            line: Some(4),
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
            line: Some(3),
            rule: "api-key-sk",
        }
    );
}

#[test]
fn a_quoted_key_header_followed_by_its_key_is_blocked_on_the_same_line_in_arrays_and_when_encrypted() {
    let pem_hdr = format!("-----BEGIN RSA {} KEY-----", "PRIVATE");
    let pem_end = format!("-----END RSA {} KEY-----", "PRIVATE");
    let b64 = "MIIEpAIBAAKCAQEA2mZ3k8vX9pL4qW7rT1yU6iO0aS5dF8gH2jK4lZ9xC3vB6nM1";

    // (label, path, line of the header, text)
    let cases: [(&str, &str, usize, String); 3] = [
        // (a) Same-line concatenation after closing quote inside a test file
        ("same-line-concat", "src/tests.rs", 1, format!("const P: &str = \"{pem_hdr}\\n\" + \"{b64}\";\n")),
        // (b) Encrypted multiline PEM array with Proc-Type before base64 body
        (
            "encrypted-pem-array",
            "src/tests.rs",
            2,
            format!("const LINES: &[&str] = &[\n    \"{pem_hdr}\",\n    \"Proc-Type: 4,ENCRYPTED\",\n    \"DEK-Info: AES-128-CBC,0123456789ABCDEF\",\n    \"\",\n    \"{b64}\",\n    \"{pem_end}\",\n];\n"),
        ),
        // (c) Multiline PEM array with comment/blank line before base64 body
        (
            "comment-separated-pem-array",
            "src/tests.rs",
            2,
            format!("const LINES: &[&str] = &[\n    \"{pem_hdr}\",\n    // key body follows\n    \"\",\n    \"{b64}\",\n];\n"),
        ),
    ];

    for (label, path, line, body) in cases {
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
                line: Some(line),
                rule: "private-key-pem",
            },
            "case {label}"
        );
    }
}

fn msg_names_line(err: &OutgoingFailure, line: usize) -> bool {
    let named = format!("línea {line}, ");
    err.compute_message(true).contains(&named) && err.publish_message().contains(&named)
}

fn commit_text(dir: &Path, files: &[(&str, &str)], message: &str) -> String {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (*path, text.as_bytes())).collect();
    commit_files(dir, &files, message)
}

/// What the inspection says of each commit of a history, sent one after another: the first is already there.
fn inspect_history(commits: &[&[(&str, &str)]]) -> Vec<Result<usize, OutgoingFailure>> {
    let repo = new_repo();
    let mut base = commit_text(&repo.0, &[("README.md", "init\n")], "init");
    commits
        .iter()
        .map(|files| {
            let tip = commit_text(&repo.0, files, "change");
            let said = inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip.clone()], &[base.clone()]);
            base = tip;
            said
        })
        .collect()
}

/// Where a single commit with one file is stopped, if it is.
fn stopped(path: &str, text: &str) -> Option<(Option<usize>, &'static str)> {
    let files = [(path, text)];
    match inspect_history(&[files.as_slice()]).remove(0) {
        Ok(_) => None,
        Err(OutgoingFailure::SecretMatch { line, rule, .. }) => Some((line, rule)),
        Err(other) => panic!("{path}: {other:?}"),
    }
}

fn key_header() -> String {
    format!("-----BEGIN RSA {} KEY-----", "PRIVATE")
}

/// The body of a private key made up here, so that no file carries one: the DER opens as `head` says and goes on at random
/// up to `size` bytes.
fn key_body(head: &[u8], size: usize) -> String {
    let mut der = head.to_vec();
    let mut seed = 2026u32;
    while der.len() < size {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        der.push((seed >> 16) as u8);
    }
    crate::terminal::base64::encode(&der)
}

/// PKCS#1, 2048 bits: 1188 bytes after its own four.
fn rsa_body() -> String {
    key_body(&[0x30, 0x82, 0x04, 0xa4, 2, 1, 0, 2, 0x82, 1, 1, 0], 1192)
}

/// PKCS#8 of Ed25519, the shortest there is: 48 bytes, a single line.
fn ed25519_body() -> String {
    key_body(&[0x30, 0x2e, 2, 1, 0, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20], 48)
}

/// The other ways a private key is written: longer, locked with a password, in DER of another kind, or not in DER.
fn other_bodies() -> [(&'static str, String); 10] {
    [
        ("PKCS#8 of RSA", key_body(&[0x30, 0x82, 0x04, 0xbd, 2, 1, 0, 0x30, 0x0d, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1], 1217)),
        ("PKCS#1 of 8192 bits", key_body(&[0x30, 0x82, 0x12, 0x27, 2, 1, 0, 2, 0x82, 4, 1, 0], 4651)),
        ("SEC1 of P-256", key_body(&[0x30, 0x77, 2, 1, 1, 4, 0x20], 121)),
        ("SEC1 of P-384", key_body(&[0x30, 0x81, 0xa4, 2, 1, 1, 4, 0x30], 167)),
        ("locked PKCS#8", key_body(&[0x30, 0x82, 0x05, 0x0e, 0x30, 0x40, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 0x0d], 1298)),
        ("locked PKCS#8, short", key_body(&[0x30, 0x81, 0x9b, 0x30, 0x57, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 0x0d], 158)),
        ("locked PKCS#8, the old way", key_body(&[0x30, 0x57, 0x30, 0x1b, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 3], 89)),
        ("OpenSSH", key_body(b"openssh-key-v1\0\0\0\0\x04none", 260)),
        ("OpenPGP of RSA", key_body(&[0x95, 0x05, 0x86, 4, 0x65, 0x1f, 0x2e, 0x3d, 1, 0x0c, 0], 1415)),
        ("OpenPGP of Ed25519", key_body(&[0x94, 0x58, 4, 0x65, 0x1f, 0x2e, 0x3d, 22, 9, 0x2b], 420)),
    ]
}

fn wrapped(body: &str) -> String {
    body.as_bytes().chunks(64).map(|line| format!("{}\n", String::from_utf8_lossy(line))).collect()
}

/// The commit that stopped a launch on the VM only quoted, in a comment, the header this file looks for. Nothing here is
/// a credential, and once it is in the history no later commit can take it out.
#[test]
fn text_about_credentials_is_not_a_credential() {
    let (header, body) = (key_header(), rsa_body());
    let first_line = &body[..64];
    let own_code = format!(
        "/// (either header-only like `\"{header}\"` or a short escaped fixture\n/// like `\"{header}\\nabc\"`) with no key body.\nconst HEADER: &str = \"{header}\";\n// scheme://user:{}@host, not a template.\nconst ALPHABET: &[u8; 64] = b\"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/\";\nfn {}_approval_is_bound_to_a_local_manifest_and_the_actual_script() {{}}\n",
        "password", "npm"
    );
    let readme = format!("Una clave empieza por `{header}`.\n\n    DATABASE_URL=postgres://postgres:{}@localhost:5432/app\n", "postgres");
    // A sample, closed with no key inside; and what goes with a private key and is public.
    let guide = format!(
        "```\n{header}\n...\n-----END RSA {} KEY-----\n```\n\nEmpieza por `{header}`. La pública es otra:\n\n    ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI{} yo@pc\n    SHA256:{}\n",
        "PRIVATE",
        &body[70..113],
        &body[120..163]
    );
    let template = format!("pub fn pem(body: &str) -> String {{\n    format!(\"{header}\\n{{body}}\\n-----END RSA {} KEY-----\")\n}}\n", "PRIVATE");
    // A test may carry one line of a long key next to a header: a line opens nothing. Nor does the name of a type.
    let window_test = format!(
        "let body = \"{first_line}\";\n{}let out = \"{header}\";\nlet key: Ed25519PrivateKey = Ed25519PrivateKey::new(X509Name::new());\n",
        "let _ = 0;\n".repeat(20)
    );
    // More names: the short ones go among other words, and the long one is mostly lower case.
    let keys_test = format!(
        "assert!(text.contains(\"{header}\"));\nlet sign = Ed25519KeyPair::generate();\nlet seal = X25519KeyPair::generate();\nassert_eq!(names(), [\"PBKDF2WithHmacSHA256\", \"PBEWithSHA1AndDESede\"]);\nlet pem = key.ExportEncryptedPkcs8PrivateKeyPem(how);\n"
    );
    // Made up in plain sight, whatever the machine.
    let net_test = format!(
        "let cases = [\n    \"postgres://admin:{0}-fake@db/app\",\n    \"https://bot:{0}-dummy@github.com/o/r.git\",\n    \"https://a:{0}@cluster.example.net/x\",\n    \"https://a:{0}@db.test/x\",\n    \"{1}-syntheticCredential987654321\",\n];\n",
        "s3cretpw9", "sk"
    );
    let files = [
        ("src/guard.rs", own_code.as_str()),
        ("README.md", readme.as_str()),
        ("docs/claves.md", guide.as_str()),
        ("src/pem.rs", template.as_str()),
        ("src/window/tests.rs", window_test.as_str()),
        ("src/keys/tests.rs", keys_test.as_str()),
        ("src/net/tests.rs", net_test.as_str()),
    ];
    for (path, text) in files {
        assert_eq!(stopped(path, text), None, "{path}");
    }

    // The same goes for the message of a commit.
    let repo = new_repo();
    let base = commit_text(&repo.0, &[("README.md", "init\n")], "init");
    let message = format!("fix: look for \"{header}\" and scheme://user:{}@host in the middle of a line", "password");
    let tip = commit_text(&repo.0, &[("a.txt", "a\n")], &message);
    assert_eq!(inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip], &[base]), Ok(1));
}

/// What is already in the repository travels with any commit that edits or moves it, and a commit cannot be corrected
/// once it is in the history. This notices it before that.
#[test]
fn every_tracked_file_of_this_repository_could_be_sent() {
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() else { return };
    // Without Git, or outside a checkout, there is nothing to list. `git grep` answers 1 when nothing matches.
    let listed = |args: &[&str]| -> Option<Vec<String>> {
        let out = Command::new("git").args(args).current_dir(root).output().ok()?;
        matches!(out.status.code(), Some(0 | 1))
            .then(|| String::from_utf8_lossy(&out.stdout).split_terminator('\0').map(str::to_owned).collect())
    };
    let matching = |binary: bool| listed(&["grep", "-z", "-l", "-E", "-e", &line_pattern(binary)]);
    let (Some(tracked), Some(matched), Some(proven)) = (listed(&["ls-files", "-z"]), matching(false), matching(true)) else {
        return;
    };
    let mut stopped: Vec<String> = tracked.into_iter().filter(|path| sensitive(path)).collect();
    for path in matched {
        let Ok(bytes) = fs::read(root.join(&path)) else { continue };
        if bytes.contains(&0) {
            if proven.contains(&path) {
                stopped.push(format!("{path} (binary)"));
            }
            continue;
        }
        let source: Rc<str> = String::from_utf8_lossy(&bytes).into();
        for (i, line) in source.lines().enumerate() {
            if let Some(rule) = finding(&path, line, i + 1, &mut || Ok(source.clone())).unwrap() {
                stopped.push(format!("{path}:{} ({rule})", i + 1));
            }
        }
    }
    assert!(stopped.is_empty(), "this would stop every later send; write it in pieces, with `concat!` or `format!`:\n{}", stopped.join("\n"));
}

#[test]
fn a_file_name_with_spaces_is_inspected_like_any_other() {
    let path = "docs/mis notas/guía de claves.md";
    let quoted = format!("Una clave empieza por `{}`.\n", key_header());
    let more = format!("{quoted}\nY acaba con `{}`.\n", key_header());
    let leak = format!("{more}\n    {}\n", real_sk_secret());
    let said = inspect_history(&[&[(path, quoted.as_str())], &[(path, more.as_str())], &[(path, leak.as_str())]]);
    assert_eq!((&said[0], &said[1]), (&Ok(1), &Ok(1)));
    let Err(OutgoingFailure::SecretMatch { path: named, line, rule, .. }) = &said[2] else { panic!("{:?}", said[2]) };
    assert_eq!((named.as_str(), *line, *rule), (path, Some(5), "api-key-sk"));
}

#[test]
fn a_private_key_is_blocked_however_it_is_written() {
    let (header, body, short) = (key_header(), rsa_body(), ed25519_body());
    let lines = wrapped(&body);
    let far = "// nothing here\n".repeat(40);
    let cases: [(&str, &str, String, usize); 10] = [
        ("key file", "docs/key.txt", format!("{header}\n{lines}"), 1),
        // How a key file starts, unless its block closes with too little inside to be a key.
        ("header on its own line", "docs/template.md", format!("Pega tu clave:\n\n  {header}\n  ...\n"), 3),
        (
            "a block with something inside",
            "docs/template.md",
            format!("{header}\n{}\n-----END RSA {} KEY-----\n", "Zk8v Q2mT 7xW4 ".repeat(4), "PRIVATE"),
            1,
        ),
        ("commented out", "src/prod.rs", format!("// {header}\n// {}\n", lines.replace('\n', "\n// ")), 1),
        ("one line in a document", "docs/a.md", format!("Usa `{header}\\n{}`.\n", lines.replace('\n', "\\n")), 1),
        ("in a test", "src/tests.rs", format!("let k = \"{header}\\n{}\";\n", lines.replace('\n', "\\n")), 1),
        // The key in a constant and the header somewhere else in the file.
        ("apart, on one line", "src/prod.rs", format!("const BODY: &str = \"{body}\";\n{far}const HEADER: &str = \"{header}\";\n"), 1),
        ("apart, in lines", "src/prod.rs", format!("const HEADER: &str = \"{header}\";\n{far}const BODY: &str = \"\n{lines}\";\n"), 43),
        ("apart, in a test", "src/tests.rs", format!("const HEADER: &str = \"{header}\";\n{far}const BODY: &str = \"{body}\";\n"), 42),
        ("apart, the shortest key", "src/prod.rs", format!("const HEADER: &str = \"{header}\";\n{far}const BODY: &str = \"{short}\";\n"), 42),
    ];
    for (label, path, text, line) in cases {
        assert_eq!(stopped(path, &text), Some((Some(line), "private-key-pem")), "{label}");
    }
}

/// The header may stay in the code that reads the key, in another file or in a commit already sent.
#[test]
fn a_private_key_is_blocked_without_its_header() {
    let key = Some((Some(2), "private-key-pem"));
    for (label, body) in other_bodies().into_iter().chain([("PKCS#1", rsa_body()), ("PKCS#8 of Ed25519", ed25519_body())]) {
        assert_eq!(stopped("config/app.yml", &format!("jwt:\n  private-key: {body}\n")), key, "{label}");
        let lines = wrapped(&body).replace('\n', "\n    ");
        assert_eq!(stopped("config/app.yml", &format!("private-key: |\n    {lines}\n")), key, "{label}, in lines");
    }
    // JSON may escape the slashes of a key, as PHP does, or its plus signs, as .NET does.
    let head = [0x30u8, 0x82, 0x04, 0xa4, 2, 1, 0, 2, 0x82, 1, 1, 0];
    let slashes = key_body(&[head.as_slice(), &[0xff; 3]].concat(), 1192).replace('/', "\\/");
    let pluses = key_body(&[head.as_slice(), &[0xfb, 0xef, 0xbe]].concat(), 1192).replace('+', "\\u002B");
    for (label, body) in [("slashes", slashes), ("plus signs", pluses)] {
        assert_eq!(stopped("config/pay.json", &format!("{{\n  \"private_key\": \"{body}\"\n}}\n")), key, "escaped {label}");
    }
    // An old locked key starts with its fields, and nothing in its bytes says what it is.
    let locked = wrapped(&key_body(&[0x5a], 600));
    let text = format!("Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,{}\n\n{locked}", "0F".repeat(16));
    assert_eq!(stopped("keys/old.txt", &text), key, "locked PEM");

    // What is public starts otherwise: a public key and a certificate. A picture may start like an OpenPGP key by chance,
    // but not go on like one: no number has that many bits.
    let public = key_body(&[0x30, 0x82, 1, 0x22, 0x30, 0x0d, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1, 5, 0], 294);
    let certificate = key_body(&[0x30, 0x82, 3, 0x4d, 0x30, 0x82, 2, 0x35, 0xa0, 3, 2, 1, 2, 2], 849);
    let picture = key_body(&[0x95, 0x05, 0x86, 4, 0x65, 0x1f, 0x2e, 0x3d, 1, 0xff], 1415);
    let text = format!("jwt:\n  public-key: {public}\n  certificate: {certificate}\npicture: {picture}\n");
    assert_eq!(stopped("config/app.yml", &text), None);
}

#[test]
fn a_key_is_blocked_when_it_arrives_after_its_header_or_before_it() {
    let header = format!("pub const HEADER: &str = \"{}\";\n", key_header());
    let body = format!("const BODY: &str = \"{}\";\n", rsa_body());
    let both = format!("{header}fn a() {{}}\n{body}");
    let said = inspect_history(&[&[("src/pem.rs", header.as_str())], &[("src/pem.rs", both.as_str())]]);
    assert_eq!(said[0], Ok(1), "a header alone is public text");
    assert!(matches!(&said[1], Err(OutgoingFailure::SecretMatch { line: Some(3), rule: "private-key-pem", .. })), "{:?}", said[1]);

    let said = inspect_history(&[&[("src/pem.rs", body.as_str())], &[("src/pem.rs", both.as_str())]]);
    for said in &said {
        assert!(matches!(said, Err(OutgoingFailure::SecretMatch { line: Some(1), rule: "private-key-pem", .. })), "{said:?}");
    }
}

#[test]
fn an_address_with_a_password_only_passes_as_an_example() {
    let address = |password: &str, host: &str| format!("postgres://admin:{password}@{host}/app");
    let real = "s3cretpw9";
    let cases = [
        ("comment, a real host", "src/db.rs", format!("// {}\n", address(real, "db.corp.internal"))),
        ("comment, a host that only starts like this PC", "src/db.rs", format!("// {}\n", address(real, "localhost.corp.internal"))),
        ("comment, a machine of the local network", "src/db.rs", format!("// {}\n", address(real, "nas"))),
        // The password holds an `@`, and what comes before it looks like a placeholder.
        ("comment, a password with an at sign", "src/db.rs", format!("// {}\n", address("Password@123", "db.corp.internal"))),
        ("document, a real host", "docs/db.md", format!("{}\n", address(real, "db.corp.internal"))),
        ("test, a real host", "src/db/tests.rs", format!("let u = \"{}\";\n", address(real, "db.corp.internal"))),
        ("test, a machine of the local network", "src/db/tests.rs", format!("let u = \"{}\";\n", address(real, "buildbox"))),
        ("code, this PC", "src/db.rs", format!("const U: &str = \"{}\";\n", address(real, "localhost"))),
        // A tunnel to the real one ends on this PC too.
        ("comment, this PC", "src/db.rs", format!("// {}\n", address(real, "localhost"))),
        ("document, this PC", "docs/db.md", format!("{}\n", address(real, "127.0.0.1"))),
        ("test, this PC", "src/db/tests.rs", format!("let u = \"{}\";\n", address(real, "localhost"))),
        // One word may be a machine of the local network, even one reserved for examples.
        ("test, a machine called just test", "src/db/tests.rs", format!("let u = \"{}\";\n", address(real, "test"))),
        ("document, a machine called just test", "docs/db.md", format!("{}\n", address(real, "test"))),
        // The last `@` belongs to something else.
        ("document, next to a mail", "docs/db.md", format!("|postgres://admin:{real}@db.corp.internal|ops@example.com|\n")),
        ("code, a placeholder", "src/db.rs", format!("const U: &str = \"{}\";\n", address("password", "db.corp.internal"))),
        // Code that starts like a comment.
        ("an option of a script", "deploy.sh", format!("  --env URL={} \\\n", address("password", "db.corp.internal"))),
        ("a constant of C", "src/db.h", format!("#define URL \"{}\"\n", address("password", "db.corp.internal"))),
        ("a pointer of C", "src/db.c", format!("*url = \"{}\";\n", address("password", "db.corp.internal"))),
    ];
    for (label, path, text) in cases {
        assert_eq!(stopped(path, &text), Some((Some(1), "url-with-password")), "{label}");
    }
}

/// The key of one's own server may be plain words, so in a test only one made up in plain sight passes.
#[test]
fn a_key_chosen_by_hand_is_blocked_in_a_test_too() {
    let text = format!("let key = \"{}-acme-gateway-main-key\";\n", "sk");
    assert_eq!(stopped("src/net/tests.rs", &text), Some((Some(1), "api-key-sk")));
}

#[test]
fn a_key_or_a_token_in_a_commit_message_is_blocked() {
    let header = key_header();
    let key = format!("clave:\n\n{header}\n{}", wrapped(&rsa_body()));
    let quoted = format!("usa \"{header}\\n{}\"", wrapped(&rsa_body()).replace('\n', "\\n"));
    let address = format!("usa postgres://admin:{}@localhost/app", "s3cretpw9");
    for (message, rule) in [(key, "private-key-pem"), (quoted, "private-key-pem"), (address, "url-with-password")] {
        let repo = new_repo();
        let base = commit_text(&repo.0, &[("README.md", "init\n")], "init");
        let tip = commit_text(&repo.0, &[("a.txt", "a\n")], &message);
        let commit = tip[..8].to_owned();
        assert_eq!(inspect_outgoing_detailed(&SystemRunner, &repo.0, &[tip], &[base]), Err(OutgoingFailure::SecretInMessage { commit, rule }));
    }
}

#[test]
fn what_an_edit_writes_is_stopped_only_when_it_looks_like_a_real_credential() {
    let value = "a1b2c3d4".repeat(3);
    let stops = |path: &str, before: &str, after: &str| written_secret(path, before, after).is_some();
    assert!(stops("conf.py", "", &format!("db_password = \"{value}\"\n")) && stops("conf.json", "", &format!("{{ \"api_key\": \"{value}\" }}\n")));
    let same = format!("db_password = \"{value}\"\n");
    assert!(!stops("conf.py", &same, &format!("{same}x = 1\n")), "it was already there");
    for text in ["password = input('password')\n".to_owned(), "api_key = os.environ['SERVICE_API_KEY_1234']\n".into(), format!("password_hash = \"{value}\"\n"), "let token = next_token();\n".into(), format!("id = \"{value}\"\n")] {
        assert!(!stops("conf.py", "", &text), "{text}");
    }
}

#[test]
fn repeated_character_placeholder_tokens_pass_only_in_test_code() {
    let dummy = format!("sk-ant-api03-{}", "A".repeat(32));
    let line = format!("let title = \"{dummy}\";\n");
    assert_eq!(stopped("src-tauri/src/aether/compute/auto/chat/tests/away.rs", &line), None);
    assert_eq!(stopped("src/prod.rs", &line), Some((Some(1), "api-key-sk")));
    let short_repeat = format!("sk-ant-api03-{}K9xR4mQ2vL8pN7wT3yB6zF", "A".repeat(4));
    assert_eq!(
        stopped("src-tauri/src/aether/compute/auto/chat/tests/away.rs", &format!("let k = \"{short_repeat}\";\n")),
        Some((Some(1), "api-key-sk"))
    );
}
